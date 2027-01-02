//! 方向光阴影的 CPU 侧拟合包含单级基线和 4 级 CSM。
//!
//! 从 `shadow.rs` 拆出来只为守住 600 行预算：这里是纯函数（可单测），
//! `shadow.rs` 只剩 GPU 深度图 / 管线。

use super::camera::{look_at_rh, mul, orthographic_rh, Mat4};
use super::shot::Bounds;

pub use xgc_base::render_settings::DEFAULT_SHADOW_RESOLUTION as SHADOW_RESOLUTION;
/// 接收端深度偏置，以各级受光视锥拟合时的 NDC 深度为单位。
pub const SHADOW_DEPTH_BIAS: f32 = 0.0022;
/// 拟合半径上限：防止"有物体飞出视野"把深度精度吃光。
const MAX_SHADOW_DISTANCE: f32 = 120.0;
/// 级联层数。
pub const SHADOW_CASCADES: usize = 4;
/// 级联切分的对数与均匀混合系数（practical split scheme）。
const SHADOW_SPLIT_LAMBDA: f32 = 0.7;

/// 由光线传播方向 + 场景包围盒拟合正交光视图投影；空场景返回 `None`。
///
/// 光源从场景中心**逆着光**退开 `2r+1`，正交半宽 `r × 1.02`，
/// near / far 罩住整球。
pub fn fit_directional_shadow(direction: [f32; 3], bounds: &Bounds) -> Option<Mat4> {
    if bounds.is_empty() {
        return None;
    }
    let length =
        (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2])
            .sqrt();
    let dir = if length > 1e-6 {
        [
            direction[0] / length,
            direction[1] / length,
            direction[2] / length,
        ]
    } else {
        [0.0, -1.0, 0.0]
    };
    let center = bounds.center();
    let radius = bounds.radius().clamp(0.5, MAX_SHADOW_DISTANCE);
    let up = if dir[1].abs() > 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let distance = radius * 2.0 + 1.0;
    let eye = [
        center[0] - dir[0] * distance,
        center[1] - dir[1] * distance,
        center[2] - dir[2] * distance,
    ];
    let view = look_at_rh(eye, center, up);
    let extent = radius * 1.02;
    let near = (distance - radius - 1.0).max(0.01);
    let far = distance + radius + 1.0;
    let projection = orthographic_rh(-extent, extent, -extent, extent, near, far);
    Some(mul(projection, view))
}

/// 4 级方向光级联：每级的正交光视图投影 + 切分距离（相机视线方向的世界单位）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowCascades {
    pub count: usize,
    pub view_proj: [Mat4; SHADOW_CASCADES],
    /// 每级的远切分距离（`view_depth = dot(world - camera, forward)`）。
    pub splits: [f32; SHADOW_CASCADES],
    /// 受光切片与实际光源深度跨度之比，维持偏置与软阴影的世界尺寸。
    pub depth_scale: [f32; SHADOW_CASCADES],
    /// 相机视线方向（单位向量）：片元用它算视线深度来选层。
    pub forward: [f32; 3],
    /// 每级拟合框沿视线方向的深度区间（世界单位，相机为原点）。
    ///
    /// 它是**级间混合的回归判据**：`overlap > 0` 时非第 0 级的近端必须往前铺
    /// （区间下界变小），否则切分前的混合带在下一级里落在图外、混成一片全亮。
    /// 也是将来做逐级剔除时的剪枝依据。
    pub view_range: [(f32, f32); SHADOW_CASCADES],
}

/// practical split scheme：对数与均匀插值混合（λ = 0.7），单调、末级 = far。
pub fn cascade_splits(near: f32, far: f32, count: usize) -> Vec<f32> {
    if count == 0 {
        return Vec::new();
    }
    let near = near.max(1e-3);
    let far = far.max(near + 1e-3);
    let span = far - near;
    let min_gap = span / (count as f32 * 4.0);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let p = (i + 1) as f32 / count as f32;
        let log = near * (far / near).powf(p);
        let uniform = near + span * p;
        let mut d = SHADOW_SPLIT_LAMBDA * log + (1.0 - SHADOW_SPLIT_LAMBDA) * uniform;
        if let Some(prev) = out.last() {
            d = d.max(*prev + min_gap);
        }
        out.push(d.min(far));
    }
    if let Some(last) = out.last_mut() {
        *last = far;
    }
    out
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

fn normalize(a: [f32; 3]) -> Option<[f32; 3]> {
    let len = length(a);
    if !len.is_finite() || len < 1e-9 {
        return None;
    }
    Some([a[0] / len, a[1] / len, a[2] / len])
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// 近 / 远平面各四个角。
type FrustumQuads = ([[f32; 3]; 4], [[f32; 3]; 4]);

/// 透视矩阵求逆后反推近 / 远平面的四个角（NDC z = 0 / 1，与 `perspective_rh_zo` 一致）。
fn frustum_corners(inv_view_proj: Mat4) -> Option<FrustumQuads> {
    let mut near = [[0.0; 3]; 4];
    let mut far = [[0.0; 3]; 4];
    for (index, (x, y)) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
        .into_iter()
        .enumerate()
    {
        for (plane, z, target) in [(0, 0.0f32, &mut near), (1, 1.0f32, &mut far)] {
            let _ = plane;
            let clip = super::camera::transform_point(inv_view_proj, [x, y, z, 1.0]);
            if !clip[3].is_finite() || clip[3].abs() < 1e-6 {
                return None;
            }
            target[index] = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
        }
    }
    Some((near, far))
}

/// 沿视线将相机视锥切成 4 段，逐段拟合紧致正交光视锥。
///
/// `offset` 是拟合空间原点相对世界零点的偏移，只用于稳定光空间纹素网格。
/// `overlap`（0.0~1.0）是**级间混合**的重叠量：非零时每一级（第 0 级除外）的
/// 近端按上一层的远端距离乘 `overlap` 延伸，于是切分前那条混合带里的片元在两级里都
/// 采得到（不铺的话下一级的图在切分处根本没覆盖，混进去等于混一团"全亮"）。
/// `0.0` 时只拟合本级的视锥切片。
#[allow(clippy::too_many_arguments)]
pub fn cascade_shadow_matrices(
    offset: [f64; 3],
    inv_view_proj: Mat4,
    camera_pos: [f32; 3],
    direction: [f32; 3],
    scene: &Bounds,
    resolution: u32,
    count: usize,
    overlap: f32,
) -> Option<ShadowCascades> {
    if count == 0 || count > SHADOW_CASCADES || scene.is_empty() {
        return None;
    }
    let (near_q, far_q) = frustum_corners(inv_view_proj)?;
    let quad_center = |q: &[[f32; 3]; 4]| {
        [
            (q[0][0] + q[1][0] + q[2][0] + q[3][0]) / 4.0,
            (q[0][1] + q[1][1] + q[2][1] + q[3][1]) / 4.0,
            (q[0][2] + q[1][2] + q[2][2] + q[3][2]) / 4.0,
        ]
    };
    let near_center = quad_center(&near_q);
    let far_center = quad_center(&far_q);
    let forward = normalize(sub(far_center, near_center))?;
    let near_d = dot(sub(near_center, camera_pos), forward).max(0.0);
    let far_plane_d = dot(sub(far_center, camera_pos), forward);
    if !far_plane_d.is_finite() || far_plane_d <= near_d + 1e-3 {
        return None;
    }
    // 覆盖距离取场景在视线方向上用到的最远处。
    let mut scene_far = f32::NEG_INFINITY;
    for corner in scene.corners() {
        scene_far = scene_far.max(dot(sub(corner, camera_pos), forward));
    }
    let mut far_d = scene_far.min(MAX_SHADOW_DISTANCE).min(far_plane_d);
    if !far_d.is_finite() || far_d < near_d + 0.5 {
        far_d = far_plane_d.min(MAX_SHADOW_DISTANCE);
    }
    if far_d <= near_d + 1e-3 {
        return None;
    }
    let splits = cascade_splits(near_d, far_d, count);
    let dir = normalize(direction).unwrap_or([0.0, -1.0, 0.0]);
    let up = if dir[1].abs() > 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let span = far_plane_d - near_d;
    let at = |d: f32| ((d - near_d) / span).clamp(0.0, 1.0);
    let res = resolution.max(1) as f32;
    // 光轴只取决于太阳方向。用两个邻域位置相减求方向会把舍入误差放大到远处的吸附网格上。
    let axes = look_at_rh([0.; 3], dir, up);
    // 光源视图的 +Z 轴朝向来光。场景盒在这条轴上的支撑点给出离光源最近的可能投射体。
    let upstream = [axes[2], axes[6], axes[10]];
    let closest = dot(
        upstream,
        std::array::from_fn(|i| {
            if upstream[i] >= 0. {
                scene.max[i]
            } else {
                scene.min[i]
            }
        }),
    );
    let mut out = ShadowCascades {
        count,
        view_proj: [super::camera::IDENTITY; SHADOW_CASCADES],
        splits: [0.0; SHADOW_CASCADES],
        depth_scale: [1.; SHADOW_CASCADES],
        forward,
        view_range: [(0.0, 0.0); SHADOW_CASCADES],
    };
    for c in 0..count {
        let d0 = if c == 0 { near_d } else { splits[c - 1] };
        let d1 = splits[c];
        // 上一级只在自身可见区间内混向本级。按片元的 split - split * blend
        // 拟合，不能用本级跨度代替切分距离，否则侧光下混合带角点会出图。
        let fit_near = if c > 0 && overlap.is_finite() && overlap > 0.0 {
            let previous_near = if c == 1 { near_d } else { splits[c - 2] };
            (d0 - d0 * overlap).max(previous_near)
        } else {
            d0
        };
        let (t0, t1) = (at(fit_near), at(d1));
        let mut corners = [[0.0f32; 3]; 8];
        for k in 0..4 {
            corners[k] = lerp(near_q[k], far_q[k], t0);
            corners[k + 4] = lerp(near_q[k], far_q[k], t1);
        }
        let center = [
            corners.iter().map(|c| c[0]).sum::<f32>() / 8.0,
            corners.iter().map(|c| c[1]).sum::<f32>() / 8.0,
            corners.iter().map(|c| c[2]).sum::<f32>() / 8.0,
        ];
        let radius = corners
            .iter()
            .fold(0.0f32, |m, c| m.max(length(sub(*c, center))))
            .clamp(0.5, MAX_SHADOW_DISTANCE);
        let eye = [
            center[0] - dir[0] * (radius * 2.0 + 1.0),
            center[1] - dir[1] * (radius * 2.0 + 1.0),
            center[2] - dir[2] * (radius * 2.0 + 1.0),
        ];
        let mut view = axes;
        for row in 0..3 {
            view[12 + row] = -dot([view[row], view[row + 4], view[row + 8]], eye);
        }
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for corner in corners {
            let p = super::camera::transform_point(view, [corner[0], corner[1], corner[2], 1.0]);
            if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
                return None;
            }
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        // 每轴独立拟合，短轴也用满纹理。两侧各留两纹素，覆盖半纹素取整与帐篷核。
        // view 跟随相机平移，先去掉它的平移量，在固定的光源坐标上对齐再转回。
        let align = |axis: usize| {
            let raw = ((max[axis] - min[axis]) * 0.5).max(0.05);
            let middle = (min[axis] + max[axis]) * 0.5;
            if res <= 4.0 {
                return (middle - raw, middle + raw);
            }
            // 覆盖尺寸向上取整到每个二倍区间 128 档，最多多铺 1/128。
            // 换原点时逆投影的微小波动不应随绝对距离放大成整纹素跳跃。
            let required = 2.0 * raw / (res - 4.0);
            let texel = f32::from_bits((required.to_bits() + 0xffff) & !0xffff);
            let half = texel * res * 0.5;
            let translation = view[12 + axis];
            // 在同一世界光空间对齐。只把原点投影到阴影平面，避免远处物体先转成单精度绝对坐标。
            let phase = offset[0] * f64::from(view[axis])
                + offset[1] * f64::from(view[4 + axis])
                + offset[2] * f64::from(view[8 + axis]);
            let texel = f64::from(texel);
            let absolute = f64::from(middle) - f64::from(translation) + phase;
            let snapped = middle + ((absolute / texel).round() * texel - absolute) as f32;
            (snapped - half, snapped + half)
        };
        let (left, right) = align(0);
        let (bottom, top) = align(1);
        let pad = radius * 0.05 + 1.0;
        let receiver_near = (-max[2] - pad).max(0.01);
        let far_z = -min[2] + pad;
        if far_z <= receiver_near + 1e-3 {
            return None;
        }
        // 只向上游扩展，覆盖画外遮挡物。正交光的近面允许越过虚拟光眼。
        // 最多额外覆盖一个阴影距离，避免远处分区无限稀释本级深度精度。
        let reach = (closest + view[14] - max[2]).clamp(0., MAX_SHADOW_DISTANCE);
        let near_z = receiver_near - reach;
        out.depth_scale[c] = (far_z - receiver_near) / (far_z - near_z);
        let projection = orthographic_rh(left, right, bottom, top, near_z, far_z);
        out.view_proj[c] = mul(projection, view);
        out.splits[c] = d1;
        // 拟合框沿视线方向的跨度：反推 8 个角点再投影到 `forward`。斜射光下框沿
        // 光线方向被拉长，能装下视线深度之外的投影物，所以这个区间只用来做
        // 剪枝与回归，不当作"框内"的判据。
        let inverse = super::camera::invert(out.view_proj[c])?;
        let mut dmin = f32::INFINITY;
        let mut dmax = f32::NEG_INFINITY;
        for i in 0..8 {
            let ndc = [
                if i & 1 == 0 { -1.0 } else { 1.0 },
                if i & 2 == 0 { -1.0 } else { 1.0 },
                if i & 4 == 0 { 0.0 } else { 1.0 },
                1.0,
            ];
            let point = super::camera::transform_point(inverse, ndc);
            if !point[0].is_finite() || !point[1].is_finite() || !point[2].is_finite() {
                return None;
            }
            let d = dot(sub([point[0], point[1], point[2]], camera_pos), forward);
            dmin = dmin.min(d);
            dmax = dmax.max(d);
        }
        if !dmin.is_finite() || !dmax.is_finite() {
            return None;
        }
        out.view_range[c] = (dmin, dmax);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotating_camera_keeps_the_entire_shader_blend_band_in_both_maps() {
        use crate::camera::{invert, perspective_rh_zo, transform_point};
        let scene = Bounds {
            min: [-8., -5., -8.],
            max: [8., 5., 8.],
        };
        let projection = perspective_rh_zo(60.0f32.to_radians(), 16. / 9., 1., 6.);
        let tangent = 30.0f32.to_radians().tan();
        for frame in -12..=12 {
            let (s, c) = (frame as f32 * 0.013).sin_cos();
            let view = look_at_rh([0.; 3], [s, 0., -c], [0., 1., 0.]);
            let inverse = invert(mul(projection, view)).unwrap();
            for blend in [0.05, 0.25, 1.0] {
                let fit = cascade_shadow_matrices(
                    [0.; 3],
                    inverse,
                    [0.; 3],
                    [1., -0.2, 0.],
                    &scene,
                    1024,
                    SHADOW_CASCADES,
                    blend,
                )
                .unwrap();
                for i in 0..SHADOW_CASCADES - 1 {
                    // 和片元着色器一样，以当前级远端距离计算带宽，止于当前级的近界。
                    let split = fit.splits[i];
                    let near = if i == 0 { 1. } else { fit.splits[i - 1] };
                    for d in [(split - split * blend).max(near), split] {
                        for x in [-1., 1.] {
                            for y in [-1., 1.] {
                                let u = x * d * tangent * (16. / 9.);
                                let p = [s * d + c * u, y * d * tangent, -c * d + s * u, 1.];
                                for layer in [i, i + 1] {
                                    let [a, b, z, w] = transform_point(fit.view_proj[layer], p);
                                    assert!(a.abs() <= w && b.abs() <= w && (0.0..=w).contains(&z),
                                        "帧 {frame} 级 {layer} 混合 {blend} 深度 {d} 投影 {a} {b} {z}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn lateral_camera_motion_keeps_world_texel_phase() {
        use super::super::camera::{invert, perspective_rh_zo, transform_point};
        let scene = Bounds {
            min: [-70., -40., -5.],
            max: [70., 40., 1.],
        };
        let fit = |x: f32| {
            let eye = [x, 0., 72.];
            let view = look_at_rh(eye, [x, 0., 0.], [0., 1., 0.]);
            let projection = perspective_rh_zo(60.0f32.to_radians(), 16. / 9., 0.25, 200.);
            cascade_shadow_matrices(
                [0.; 3],
                invert(mul(projection, view)).unwrap(),
                eye,
                [0.38, -0.26, -1.],
                &scene,
                1024,
                SHADOW_CASCADES,
                0.,
            )
            .unwrap()
        };
        let a = fit(0.);
        for x in [0.023, -0.21, 1.13] {
            let b = fit(x);
            for layer in 0..SHADOW_CASCADES {
                let point = [1., 0.5, 72. - a.splits[layer], 1.];
                let p = transform_point(a.view_proj[layer], point);
                let q = transform_point(b.view_proj[layer], point);
                for axis in 0..2 {
                    let movement = (q[axis] - p[axis]) * 512.;
                    assert!(
                        (movement - movement.round()).abs() < 0.002,
                        "第 {layer} 级轴 {axis} 移动 {movement} 纹素"
                    );
                }
            }
        }
    }

    #[test]
    fn splits_are_monotonic_and_end_at_far() {
        let splits = cascade_splits(0.1, 120.0, SHADOW_CASCADES);
        assert_eq!(splits.len(), SHADOW_CASCADES);
        for pair in splits.windows(2) {
            assert!(pair[1] > pair[0], "切分必须单调递增：{splits:?}");
        }
        assert!((splits[SHADOW_CASCADES - 1] - 120.0).abs() < 1e-3);
    }

    #[test]
    fn single_level_fit_covers_all_scene_corners() {
        let bounds = Bounds {
            min: [-3.0, -0.5, -2.0],
            max: [4.0, 6.0, 3.0],
        };
        let matrix = fit_directional_shadow([0.45, -1.0, 0.35], &bounds).expect("拟合成功");
        let inverse = super::super::camera::invert(matrix).expect("可逆");
        for corner in bounds.corners() {
            let clip = super::super::camera::transform_point(
                matrix,
                [corner[0], corner[1], corner[2], 1.0],
            );
            let ndc = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
            assert!(
                ndc[0].abs() <= 1.02 && ndc[1].abs() <= 1.02,
                "角点应在正交框内"
            );
            let back =
                super::super::camera::transform_point(inverse, [ndc[0], ndc[1], ndc[2], 1.0]);
            assert!((back[0] - corner[0]).abs() < 0.1);
        }
    }

    /// **级间混合的重叠拟合**：`overlap > 0` 时每个非第 0 级的拟合框必须往
    /// 相机方向覆盖上一级的混合带，让切分前的片元在下一级的图里也采得到。
    /// `overlap = 0`（老路径）时近端不动 —— 这条严格不等式在恒 0 的实现下是红的。
    #[test]
    fn cascade_overlap_extends_the_fit_toward_the_camera() {
        // 相机在场景外俯视时，视线深度全为正，
        // 拟合框近端的变化才不会被"框伸到相机背后"的角点盖住。
        let eye = [0.0, 6.0, 24.0];
        let view = super::super::camera::look_at_rh(eye, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let projection =
            super::super::camera::perspective_rh_zo(60.0f32.to_radians(), 16.0 / 9.0, 0.1, 200.0);
        let inverse = super::super::camera::invert(mul(projection, view)).expect("可逆");
        let bounds = Bounds {
            min: [-10.0, -0.5, -10.0],
            max: [10.0, 6.0, 10.0],
        };
        let fits = |overlap: f32| {
            cascade_shadow_matrices(
                [0.; 3],
                inverse,
                eye,
                [0.4, -1.0, 0.3],
                &bounds,
                SHADOW_RESOLUTION,
                SHADOW_CASCADES,
                overlap,
            )
            .expect("级联拟合成功")
        };
        let plain = fits(0.0);
        let blended = fits(0.25);
        // 切分点不能动：重叠改的是拟合框，不是层级划分。
        assert_eq!(plain.splits, blended.splits);
        // 第 0 级没有"上一级"，重叠对它无效 —— 矩阵与深度区间都逐位一致。
        assert_eq!(plain.view_proj[0], blended.view_proj[0]);
        assert_eq!(plain.view_range[0], blended.view_range[0]);
        for c in 1..SHADOW_CASCADES {
            // 拟合框的近端往相机方向铺了：沿视线的最小覆盖深度**严格变小**。
            // 只比"严格变小"而不比具体幅度的原因：拟合框还被纹素吸附与半径余量
            // 撑开，框角点往相机背后的投影会让近端变化远小于混合带宽度。
            assert!(
                blended.view_range[c].0 < plain.view_range[c].0,
                "第 {c} 级的近端必须更靠近相机：{:?} vs {:?}",
                blended.view_range[c],
                plain.view_range[c]
            );
        }
    }

    /// 重叠量为负数、NaN 或无穷时，应与 `0.0` 逐位一致。
    /// 缺少 `is_finite` 检查时，
    /// `+inf` 会把近端推到 0（NaN 要整层守卫都缺了才会漏进来），画面出现整条假阴影。
    #[test]
    fn cascade_overlap_garbage_is_treated_as_zero() {
        let eye = [0.0, 6.0, 24.0];
        let view = super::super::camera::look_at_rh(eye, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let projection =
            super::super::camera::perspective_rh_zo(60.0f32.to_radians(), 16.0 / 9.0, 0.1, 200.0);
        let inverse = super::super::camera::invert(mul(projection, view)).expect("相机求逆");
        let bounds = Bounds {
            min: [-10.0, -0.5, -10.0],
            max: [10.0, 6.0, 10.0],
        };
        let fits = |overlap: f32| {
            cascade_shadow_matrices(
                [0.; 3],
                inverse,
                eye,
                [0.4, -1.0, 0.3],
                &bounds,
                SHADOW_RESOLUTION,
                SHADOW_CASCADES,
                overlap,
            )
            .expect("级联拟合成功")
        };
        let plain = fits(0.0);
        for overlap in [-0.5f32, f32::NAN, f32::INFINITY] {
            let garbage = fits(overlap);
            assert!(
                plain.splits == garbage.splits,
                "垃圾重叠量不该改分界点：{overlap}"
            );
            for c in 0..SHADOW_CASCADES {
                assert!(
                    plain.view_proj[c] == garbage.view_proj[c],
                    "垃圾重叠量不该改第 {c} 级投影：{overlap}"
                );
                assert!(
                    plain.view_range[c] == garbage.view_range[c],
                    "垃圾重叠量不该改第 {c} 级深度范围：{overlap}"
                );
            }
        }
    }

    #[test]
    fn cascades_cover_the_camera_frustum() {
        let view =
            super::super::camera::look_at_rh([0.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]);
        let projection =
            super::super::camera::perspective_rh_zo(60.0f32.to_radians(), 16.0 / 9.0, 0.1, 1000.0);
        let inverse = super::super::camera::invert(mul(projection, view)).expect("可逆");
        let bounds = Bounds {
            min: [-6.0, -1.0, -30.0],
            max: [6.0, 4.0, -1.0],
        };
        let cascades = cascade_shadow_matrices(
            [0.; 3],
            inverse,
            [0.0, 0.0, 0.0],
            [0.45, -1.0, 0.35],
            &bounds,
            SHADOW_RESOLUTION,
            SHADOW_CASCADES,
            0.0,
        )
        .expect("级联拟合成功");
        assert_eq!(cascades.count, SHADOW_CASCADES);
        assert!((length(cascades.forward) - 1.0).abs() < 1e-3);
        // 级联必须**一级比一级远**：切分单调、矩阵各不相同。
        for c in 1..SHADOW_CASCADES {
            assert!(cascades.splits[c] > cascades.splits[c - 1]);
            assert_ne!(cascades.view_proj[c], cascades.view_proj[c - 1]);
        }
        // 每级切片八角都要落在拟合范围内，留出过滤边界。
        let (near_q, far_q) = frustum_corners(inverse).expect("角点");
        for c in 0..SHADOW_CASCADES {
            let d0 = if c == 0 { 0.1 } else { cascades.splits[c - 1] };
            let d1 = cascades.splits[c];
            for (near, far) in near_q.into_iter().zip(far_q) {
                for depth in [d0, d1] {
                    let [x, y, z] = lerp(near, far, (depth + near[2]) / (near[2] - far[2]));
                    let p =
                        super::super::camera::transform_point(cascades.view_proj[c], [x, y, z, 1.]);
                    let limit = 1. - 2. / SHADOW_RESOLUTION as f32;
                    assert!(
                        p[0].abs() <= limit && p[1].abs() <= limit && (0.0..=1.0).contains(&p[2]),
                        "第 {c} 级角点越界或过滤余量不足 {p:?}"
                    );
                }
            }
            let mid = (d0 + d1) * 0.5;
            let point = [
                cascades.forward[0] * mid,
                cascades.forward[1] * mid,
                cascades.forward[2] * mid,
            ];
            let clip = super::super::camera::transform_point(
                cascades.view_proj[c],
                [point[0], point[1], point[2], 1.0],
            );
            let ndc = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
            assert!(
                ndc[0].abs() <= 1.02 && ndc[1].abs() <= 1.02 && (0.0..=1.0).contains(&ndc[2]),
                "级联 {c} 没装下自己深度中点的轴线点：{ndc:?}"
            );
        }
    }
}
