//! 静止缩略图与动态预览共用采样器。只生成 RGBA 像素，背景交给显示端。
use xgc_render::{Bounds, ImageData, Mesh};

pub const WIDTH: usize = 336;
pub const HEIGHT: usize = 216;
pub const DEFAULT_YAW: f32 = -0.57;
pub const DEFAULT_PITCH: f32 = 0.32;

pub fn bounds(mesh: &Mesh, points: &[[f32; 3]]) -> Bounds {
    let mut bounds = Bounds::EMPTY;
    for i in 0..corners(mesh) {
        let index = mesh.indices.get(i).map_or(i, |v| *v as usize);
        let Some(point) = points.get(index) else {
            return Bounds::EMPTY;
        };
        bounds.union_point(*point);
    }
    bounds
}

pub fn corners(mesh: &Mesh) -> usize {
    if mesh.indices.is_empty() {
        mesh.positions.len()
    } else {
        mesh.indices.len()
    }
}

#[cfg(test)]
fn render(mesh: &Mesh, yaw: f32, pitch: f32) -> ImageData {
    project::<WIDTH, HEIGHT>(mesh, &mesh.positions, yaw, pitch).0
}

pub(crate) fn rest_pose(mesh: &Mesh) -> std::borrow::Cow<'_, [[f32; 3]]> {
    mesh.preview_positions(None)
        .expect("不指定剪辑时始终有静止姿态")
}

pub fn thumbnail(mesh: &Mesh) -> ImageData {
    project::<168, 108>(mesh, &rest_pose(mesh), DEFAULT_YAW, DEFAULT_PITCH).0
}

// 正交投影后按三角形的重心坐标插值深度和 UV。未索引的 glTF 直接使用顶点顺序。
pub fn project<const WIDTH: usize, const HEIGHT: usize>(
    mesh: &Mesh,
    vertices: &[[f32; 3]],
    yaw: f32,
    pitch: f32,
) -> (ImageData, f32) {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let mut image = ImageData {
        width: WIDTH as u32,
        height: HEIGHT as u32,
        rgba: vec![[0; 4]; WIDTH * HEIGHT],
    };
    if vertices.is_empty()
        || corners(mesh) % 3 != 0
        || mesh.indices.iter().any(|&i| i as usize >= vertices.len())
        || mesh.indices.is_empty() && vertices.len() != mesh.positions.len()
        || mesh.texture.as_ref().is_some_and(|t| {
            t.width == 0
                || t.height == 0
                || (t.width as usize)
                    .checked_mul(t.height as usize)
                    .and_then(|n| n.checked_mul(4))
                    != Some(t.rgba.len())
        })
    {
        return (image, 0.);
    }
    let mut points = Vec::with_capacity(vertices.len());
    for &[x, y, z] in vertices {
        let (x, z) = (cy * x + sy * z, cy * z - sy * x);
        let point = [x, sp * z - cp * y, sp * y + cp * z];
        if point.iter().any(|v| !v.is_finite()) {
            return (image, 0.);
        }
        points.push(point);
    }
    // 投影和尺寸都只计算实际组面的顶点，未引用的离群点不能改变取景。
    let extent = bounds(mesh, &points);
    let size = |axis: usize| extent.max[axis] - extent.min[axis];
    let scale = 0.86 * (WIDTH as f32 / size(0)).min(HEIGHT as f32 / size(1));
    if !scale.is_finite() || scale <= 0. {
        return (image, 0.);
    }
    let center = |axis: usize| (extent.min[axis] + extent.max[axis]) * 0.5;
    for point in &mut points {
        point[0] = WIDTH as f32 / 2. + (point[0] - center(0)) * scale;
        point[1] = HEIGHT as f32 / 2. + (point[1] - center(1)) * scale;
        point[2] *= scale;
    }
    let mut depth = vec![f32::NEG_INFINITY; WIDTH * HEIGHT];
    let index = |i: usize| mesh.indices.get(i).map_or(i, |&v| v as usize);
    let minus = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
    let cross = |a: [f32; 2], b: [f32; 2]| a[0] * b[1] - a[1] * b[0];
    for i in (0..corners(mesh)).step_by(3) {
        let ids = [index(i), index(i + 1), index(i + 2)];
        let [(a, za), (b, zb), (c, zc)] = ids.map(|id| {
            let [x, y, z] = points[id];
            ([x, y], z)
        });
        let e = minus(b, a);
        let f = minus(c, a);
        let area = cross(e, f);
        if area.abs() < 1e-5 {
            continue;
        }
        let nx = e[1] * (zc - za) - f[1] * (zb - za);
        let ny = f[0] * (zb - za) - e[0] * (zc - za);
        let n = (nx * nx + ny * ny + area * area).sqrt();
        let light = 0.48 + 0.5 * ((area * 0.69 - ny * 0.66 - nx * 0.29) / n).abs();
        let uv = ids.map(|id| mesh.uvs.get(id).copied().unwrap_or_default());
        let span = |axis: usize, limit: usize| {
            let min = a[axis].min(b[axis]).min(c[axis]);
            let max = a[axis].max(b[axis]).max(c[axis]);
            min as usize..(max.ceil() as usize).min(limit)
        };
        for y in span(1, HEIGHT) {
            for x in span(0, WIDTH) {
                let p = minus([x as f32 + 0.5, y as f32 + 0.5], a);
                let u = cross(p, f) / area;
                let v = cross(e, p) / area;
                let w = 1. - u - v;
                if u.min(v).min(w) < -1e-5 {
                    continue;
                }
                let z = w * za + u * zb + v * zc;
                let offset = y * WIDTH + x;
                if depth[offset] >= z {
                    continue;
                }
                depth[offset] = z;
                let mut rgb = [0.72, 0.83, 0.96];
                if let Some(t) = &mesh.texture {
                    let coord = |k: usize, len: u32| {
                        ((w * uv[0][k] + u * uv[1][k] + v * uv[2][k]).rem_euclid(1.) * len as f32)
                            as usize
                            % len as usize
                    };
                    let start = (coord(1, t.height) * t.width as usize + coord(0, t.width)) * 4;
                    rgb = std::array::from_fn(|k| t.rgba[start + k] as f32 / 255.);
                }
                let [r, g, b] = std::array::from_fn(|k| {
                    (rgb[k] * (mesh.base_color_factor[k] * light).sqrt() * 255.) as u8
                });
                image.rgba[offset] = [r, g, b, 255];
            }
        }
    }
    (image, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_vertices_do_not_shrink_the_projection_or_its_ruler() {
        let mut cube = Mesh::cube();
        let draw = |mesh: &Mesh| {
            project::<WIDTH, HEIGHT>(mesh, &mesh.positions, DEFAULT_YAW, DEFAULT_PITCH)
        };
        let (before, ruler) = draw(&cube);
        assert!(!cube.indices.is_empty() && ruler > 0.);
        let original = bounds(&cube, &cube.positions);
        cube.positions.push([1.0e6, -2.0e6, 3.0e6]);
        assert_eq!(bounds(&cube, &cube.positions), original);
        let (after, actual) = draw(&cube);
        assert_eq!(actual, ruler);
        assert!(before == after);
    }

    #[test]
    fn thumbnail_matches_the_picker_rest_pose_with_default_morph_weights() {
        let mut mesh = Mesh::new(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![0, 1, 2],
        );
        mesh.morph = Some(xgc_render::MorphTargets {
            defaults: vec![0.75],
            positions: vec![vec![[0.; 3], [0.; 3], [1., 0., 0.]]],
            ..Default::default()
        });
        let rest = mesh.preview_positions(None).unwrap();
        assert_ne!(&*rest, mesh.positions.as_slice());
        let expected = project::<168, 108>(&mesh, &rest, DEFAULT_YAW, DEFAULT_PITCH).0;
        let actual = thumbnail(&mesh);
        let changed = actual
            .rgba
            .iter()
            .zip(expected.rgba.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(changed, 0);
    }

    #[test]
    fn rotating_textured_fox_changes_preview_without_indices() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../projects/XGame/Resources/Fox.gltf");
        let fox = xgc_render::load_model(&path).unwrap();
        assert!(fox.indices.is_empty());
        assert_eq!(corners(&fox) / 3, 576);
        let first = render(&fox, -0.57, 0.32);
        let rotated = render(&fox, 0.97, 0.32);
        assert!(
            first
                .rgba
                .iter()
                .filter(|p| p[0] > p[2].saturating_add(40))
                .count()
                > 1000
        );
        assert!(
            first
                .rgba
                .iter()
                .zip(&rotated.rgba)
                .filter(|(a, b)| a != b)
                .count()
                > 1000
        );
    }

    #[test]
    fn incomplete_triangle_cannot_panic_the_preview_worker() {
        let mut cube = Mesh::cube();
        cube.indices.pop();
        let (_, scale) = project::<WIDTH, HEIGHT>(&cube, &cube.positions, 0.4, 0.15);
        assert_eq!(scale, 0.);
    }

    #[test]
    fn indexing_order_does_not_change_visible_cube_faces() {
        let mut cube = Mesh::cube();
        let first = render(&cube, 0.4, 0.15);
        assert_ne!(first.rgba[WIDTH * (HEIGHT / 2) + WIDTH / 2], [0; 4]);
        cube.indices = cube
            .indices
            .chunks_exact(3)
            .rev()
            .flatten()
            .copied()
            .collect();
        assert_eq!(first.rgba, render(&cube, 0.4, 0.15).rgba);
    }
}
