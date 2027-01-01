//! 相机矩阵：从 `render.camera` + `GlobalTransform` 生成 view-projection。
//! 列主序，WebGPU 的 NDC z ∈ [0,1]。

use xgc_world::{GlobalTransform, World};

pub type Mat4 = [f32; 16];

pub const IDENTITY: Mat4 = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// 局部 `GlobalTransform` → 模型矩阵（缩放 → 旋转 → 平移）。
pub fn model_matrix(transform: &GlobalTransform) -> Mat4 {
    let x = quat_rotate(transform.rotation, [transform.scale[0], 0.0, 0.0]);
    let y = quat_rotate(transform.rotation, [0.0, transform.scale[1], 0.0]);
    let z = quat_rotate(transform.rotation, [0.0, 0.0, transform.scale[2]]);
    [
        x[0],
        x[1],
        x[2],
        0.0, //
        y[0],
        y[1],
        y[2],
        0.0, //
        z[0],
        z[1],
        z[2],
        0.0, //
        transform.position[0],
        transform.position[1],
        transform.position[2],
        1.0,
    ]
}

/// 第一台 `active` 相机（EntityId 最小），返回 proj * view。
pub fn camera_view_projection(world: &World, width: u32, height: u32) -> Option<Mat4> {
    camera_view_projection_with_eye(world, width, height).map(|(matrix, _)| matrix)
}

/// 同上，另外给出相机世界坐标：片元着色需要它把面法线朝向相机一侧。
pub fn camera_view_projection_with_eye(
    world: &World,
    width: u32,
    height: u32,
) -> Option<(Mat4, [f32; 3])> {
    let (_, camera, transform) = world.active_camera()?;
    Some(camera_projection(&camera, &transform, width, height))
}

/// 用指定相机取景。编辑器查看备用机位时保持游戏的朝向、画幅和裁剪规则，不切换活动相机。
pub fn camera_projection(
    camera: &xgc_world::Camera,
    transform: &GlobalTransform,
    width: u32,
    height: u32,
) -> (Mat4, [f32; 3]) {
    let forward = quat_rotate(transform.rotation, [0.0, 0.0, -1.0]);
    let eye = transform.position;
    let target = [
        eye[0] + forward[0],
        eye[1] + forward[1],
        eye[2] + forward[2],
    ];
    let view = look_at_rh(eye, target, [0.0, 1.0, 0.0]);
    let aspect = f32::from(width.max(1) as u16) / f32::from(height.max(1) as u16);
    let projection = perspective_rh_zo(
        camera.fov_y_deg.to_radians(),
        aspect,
        camera.near.max(0.0001),
        camera.far,
    );
    (mul(projection, view), eye)
}

pub(super) fn game_view_projection(world: &World, width: u32, height: u32) -> (Mat4, [f32; 3]) {
    camera_view_projection_with_eye(world, width, height).unwrap_or_else(|| {
        // 没有活动相机的原有示例依赖这个固定机位，随窗口宽高计算视场。
        let eye = [5.0; 3];
        let view = look_at_rh(eye, [0.0; 3], [0.0, 1.0, 0.0]);
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let projection = perspective_rh_zo(60.0_f32.to_radians(), aspect, 0.1, 100.0);
        (mul(projection, view), eye)
    })
}

pub fn perspective_rh_zo(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y * 0.5).tan();
    [
        f / aspect.max(0.0001),
        0.0,
        0.0,
        0.0,
        0.0,
        f,
        0.0,
        0.0,
        0.0,
        0.0,
        far / (near - far),
        -1.0,
        0.0,
        0.0,
        (far * near) / (near - far),
        0.0,
    ]
}

/// 正交投影（右手，深度 [0,1]）；用于方向光阴影拟合。
pub fn orthographic_rh(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Mat4 {
    let width = (right - left).max(1e-6);
    let height = (top - bottom).max(1e-6);
    [
        2.0 / width,
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 / height,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0 / (near - far),
        0.0,
        -(right + left) / width,
        -(top + bottom) / height,
        near / (near - far),
        1.0,
    ]
}

pub fn look_at_rh(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> Mat4 {
    let forward = normalize(sub(target, eye));
    let mut right = normalize(cross(forward, up));
    if length(right) < 0.0001 {
        right = normalize(cross(forward, [0.0, 0.0, 1.0]));
    }
    let up = cross(right, forward);
    [
        right[0],
        up[0],
        -forward[0],
        0.0,
        right[1],
        up[1],
        -forward[1],
        0.0,
        right[2],
        up[2],
        -forward[2],
        0.0,
        -dot(right, eye),
        -dot(up, eye),
        dot(forward, eye),
        1.0,
    ]
}

pub fn mul(a: Mat4, b: Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for column in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[k * 4 + row] * b[column * 4 + k];
            }
            out[column * 4 + row] = sum;
        }
    }
    out
}

/// 输入坐标系平移，等价于右乘平移矩阵。双精度累加防止大数相消吞掉小的相机位移。
pub(crate) fn translate_input(mut m: Mat4, delta: [f64; 3]) -> Mat4 {
    for row in 0..4 {
        m[12 + row] = (f64::from(m[12 + row])
            + f64::from(m[row]) * delta[0]
            + f64::from(m[row + 4]) * delta[1]
            + f64::from(m[row + 8]) * delta[2]) as f32;
    }
    m
}

/// 透视射线只依赖投影的前三列。去除位置后再求逆，方向不使用反投影的齐次 w。
/// 正交视图仍按相机相对的远平面采样，保留原有的视口约定。
pub(crate) fn sky_inverse(mut view_proj: Mat4, eye: [f32; 3]) -> Mat4 {
    if [view_proj[3], view_proj[7], view_proj[11]] != [0.; 3] {
        view_proj[12..].copy_from_slice(&[0., 0., -1., 0.]);
    } else {
        view_proj = translate_input(view_proj, eye.map(f64::from));
    }
    invert(view_proj).unwrap_or(IDENTITY)
}

pub fn transform_point(matrix: Mat4, point: [f32; 4]) -> [f32; 4] {
    let mut out = [0.0; 4];
    for row in 0..4 {
        out[row] = (0..4)
            .map(|column| matrix[column * 4 + row] * point[column])
            .sum();
    }
    out
}

pub(crate) fn quat_rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [qx, qy, qz, qw] = q;
    let uv = [
        qy * v[2] - qz * v[1],
        qz * v[0] - qx * v[2],
        qx * v[1] - qy * v[0],
    ];
    let uuv = [
        qy * uv[2] - qz * uv[1],
        qz * uv[0] - qx * uv[2],
        qx * uv[1] - qy * uv[0],
    ];
    [
        v[0] + 2.0 * (qw * uv[0] + uuv[0]),
        v[1] + 2.0 * (qw * uv[1] + uuv[1]),
        v[2] + 2.0 * (qw * uv[2] + uuv[2]),
    ]
}

/// 列主序 4x4 求逆（余子式展开）；奇异矩阵返回 `None`。
///
/// 天空盒要由 NDC 反推视线方向，需要 view-projection 的逆。
pub fn invert(matrix: Mat4) -> Option<Mat4> {
    let m = matrix;
    let mut inv = [0.0f32; 16];
    inv[0] = m[5] * m[10] * m[15] - m[5] * m[11] * m[14] - m[9] * m[6] * m[15]
        + m[9] * m[7] * m[14]
        + m[13] * m[6] * m[11]
        - m[13] * m[7] * m[10];
    inv[4] = -m[4] * m[10] * m[15] + m[4] * m[11] * m[14] + m[8] * m[6] * m[15]
        - m[8] * m[7] * m[14]
        - m[12] * m[6] * m[11]
        + m[12] * m[7] * m[10];
    inv[8] = m[4] * m[9] * m[15] - m[4] * m[11] * m[13] - m[8] * m[5] * m[15]
        + m[8] * m[7] * m[13]
        + m[12] * m[5] * m[11]
        - m[12] * m[7] * m[9];
    inv[12] = -m[4] * m[9] * m[14] + m[4] * m[10] * m[13] + m[8] * m[5] * m[14]
        - m[8] * m[6] * m[13]
        - m[12] * m[5] * m[10]
        + m[12] * m[6] * m[9];
    inv[1] = -m[1] * m[10] * m[15] + m[1] * m[11] * m[14] + m[9] * m[2] * m[15]
        - m[9] * m[3] * m[14]
        - m[13] * m[2] * m[11]
        + m[13] * m[3] * m[10];
    inv[5] = m[0] * m[10] * m[15] - m[0] * m[11] * m[14] - m[8] * m[2] * m[15]
        + m[8] * m[3] * m[14]
        + m[12] * m[2] * m[11]
        - m[12] * m[3] * m[10];
    inv[9] = -m[0] * m[9] * m[15] + m[0] * m[11] * m[13] + m[8] * m[1] * m[15]
        - m[8] * m[3] * m[13]
        - m[12] * m[1] * m[11]
        + m[12] * m[3] * m[9];
    inv[13] = m[0] * m[9] * m[14] - m[0] * m[10] * m[13] - m[8] * m[1] * m[14]
        + m[8] * m[2] * m[13]
        + m[12] * m[1] * m[10]
        - m[12] * m[2] * m[9];
    inv[2] = m[1] * m[6] * m[15] - m[1] * m[7] * m[14] - m[5] * m[2] * m[15]
        + m[5] * m[3] * m[14]
        + m[13] * m[2] * m[7]
        - m[13] * m[3] * m[6];
    inv[6] = -m[0] * m[6] * m[15] + m[0] * m[7] * m[14] + m[4] * m[2] * m[15]
        - m[4] * m[3] * m[14]
        - m[12] * m[2] * m[7]
        + m[12] * m[3] * m[6];
    inv[10] = m[0] * m[5] * m[15] - m[0] * m[7] * m[13] - m[4] * m[1] * m[15]
        + m[4] * m[3] * m[13]
        + m[12] * m[1] * m[7]
        - m[12] * m[3] * m[5];
    inv[14] = -m[0] * m[5] * m[14] + m[0] * m[6] * m[13] + m[4] * m[1] * m[14]
        - m[4] * m[2] * m[13]
        - m[12] * m[1] * m[6]
        + m[12] * m[2] * m[5];
    inv[3] = -m[1] * m[6] * m[11] + m[1] * m[7] * m[10] + m[5] * m[2] * m[11]
        - m[5] * m[3] * m[10]
        - m[9] * m[2] * m[7]
        + m[9] * m[3] * m[6];
    inv[7] = m[0] * m[6] * m[11] - m[0] * m[7] * m[10] - m[4] * m[2] * m[11]
        + m[4] * m[3] * m[10]
        + m[8] * m[2] * m[7]
        - m[8] * m[3] * m[6];
    inv[11] = -m[0] * m[5] * m[11] + m[0] * m[7] * m[9] + m[4] * m[1] * m[11]
        - m[4] * m[3] * m[9]
        - m[8] * m[1] * m[7]
        + m[8] * m[3] * m[5];
    inv[15] = m[0] * m[5] * m[10] - m[0] * m[6] * m[9] - m[4] * m[1] * m[10]
        + m[4] * m[2] * m[9]
        + m[8] * m[1] * m[6]
        - m[8] * m[2] * m[5];
    let determinant = m[0] * inv[0] + m[1] * inv[4] + m[2] * inv[8] + m[3] * inv[12];
    if determinant.abs() < 1e-9 {
        return None;
    }
    let scale = 1.0 / determinant;
    Some(std::array::from_fn(|index| inv[index] * scale))
}

pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn length(v: [f32; 3]) -> f32 {
    dot(v, v).sqrt()
}

/// 零向量返回零向量（调用方各自决定退化兜底），不做 NaN。
pub(crate) fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = length(v);
    if len <= f32::EPSILON {
        [0.0, 0.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

#[cfg(test)]
mod tests {
    use super::{invert, look_at_rh, mul, perspective_rh_zo, Mat4};

    fn close(matrix: Mat4) -> bool {
        let identity = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        matrix
            .iter()
            .zip(identity)
            .all(|(value, want)| (value - want).abs() < 1e-4)
    }

    #[test]
    fn inverse_of_view_projection_is_identity_product() {
        let view = look_at_rh([3.0, 2.0, 5.0], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0]);
        let projection = perspective_rh_zo(60.0_f32.to_radians(), 16.0 / 9.0, 0.1, 100.0);
        let view_proj = mul(projection, view);
        let inverse = invert(view_proj).expect("相机矩阵可逆");
        assert!(close(mul(view_proj, inverse)), "矩阵乘逆应为单位阵");
    }

    #[test]
    fn sky_rays_preserve_rotation_aspect_and_projection_offset() {
        use super::{length, normalize, orthographic_rh, sky_inverse, sub, transform_point};
        use crate::taa::jitter_projection;

        let eye = [113., -31., 76.];
        let up = [0., 1., 0.];
        let here = look_at_rh(eye, [116., -29., 72.], up);
        let centered = look_at_rh([0.; 3], [3., 2., -4.], up);
        for projection in [
            perspective_rh_zo(1.2, 1.7, 0.1, 1000.),
            orthographic_rh(-7., 9., -5., 3., 0.1, 80.),
        ] {
            for offset in [[0., 0.], [0.001, -0.002]] {
                let matrix = jitter_projection(mul(projection, here), offset);
                let actual = sky_inverse(matrix, eye);
                // 在原点对完整相机矩阵求逆，直接取远平面的方向作独立参考。
                let reference =
                    invert(jitter_projection(mul(projection, centered), offset)).unwrap();
                for ndc in [[0., 0., 1., 1.], [-1., 1., 1., 1.], [0.7, -0.9, 1., 1.]] {
                    let [x, y, z, w] = transform_point(reference, ndc);
                    let want = normalize([x / w, y / w, z / w]);
                    let [a, b, c, _] = transform_point(actual, ndc);
                    let got = normalize([a, b, c]);
                    assert!(length(sub(got, want)) < 1e-5, "{got:?} != {want:?}");
                }
            }
        }
    }

    #[test]
    fn singular_matrix_has_no_inverse() {
        assert!(invert([0.0; 16]).is_none());
    }
}
