//! 在选择窗口独立绘制网格的静态姿态。使用渲染器解出的几何与基色贴图，
//! 只在换模型或拖动时更新小图，不占用场景的相机、选区、播放时钟和 GPU 网格缓存。
use super::{BLUE, FIELD, INK, MUTED};
use eframe::egui::{self, vec2, Color32, ColorImage, TextureHandle, Ui};
use xgc_render::Mesh;

const WIDTH: usize = 336;
const HEIGHT: usize = 216;

pub(super) struct View {
    yaw: f32,
    pitch: f32,
    texture: Option<TextureHandle>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            yaw: -0.57,
            pitch: 0.32,
            texture: None,
        }
    }
}

impl View {
    pub fn draw(&mut self, ui: &mut Ui, mesh: &Mesh, path: &str) {
        ui.horizontal(|ui| {
            let (rect, res) = ui.allocate_exact_size(
                vec2(WIDTH as f32 / 2., HEIGHT as f32 / 2.),
                egui::Sense::drag(),
            );
            let drag = res.drag_delta();
            if drag != egui::Vec2::ZERO {
                self.yaw += drag.x * 0.018;
                self.pitch = (self.pitch + drag.y * 0.018).clamp(-1.55, 1.55);
            }
            if self.texture.is_none() || drag != egui::Vec2::ZERO {
                let image = render(mesh, self.yaw, self.pitch);
                if let Some(texture) = &mut self.texture {
                    texture.set(image, egui::TextureOptions::LINEAR);
                } else {
                    self.texture = Some(ui.ctx().load_texture(
                        "mesh-preview",
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
            ui.painter().image(
                self.texture.as_ref().unwrap().id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
            res.on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text("Drag with the left mouse button to rotate");
            ui.vertical(|ui| {
                ui.colored_label(BLUE, "Drag to orbit");
                ui.label(format!(
                    "Vertices {}    Triangles {}",
                    mesh.positions.len(),
                    corners(mesh) / 3
                ));
                ui.colored_label(
                    INK,
                    format!(
                        "Joints {}    Animations {}",
                        mesh.skin.as_ref().map_or(0, |s| s.joint_nodes.len()),
                        mesh.animations.as_ref().map_or(0, |a| a.clips.len())
                    ),
                );
                if path == "builtin://capsule" {
                    ui.colored_label(MUTED, "Using a sphere mesh");
                } else if let Some(t) = &mesh.texture {
                    ui.colored_label(
                        MUTED,
                        format!("Base color texture {} × {}", t.width, t.height),
                    );
                } else {
                    ui.colored_label(MUTED, "No base color texture");
                }
            });
        });
    }
}

fn corners(mesh: &Mesh) -> usize {
    if mesh.indices.is_empty() {
        mesh.positions.len()
    } else {
        mesh.indices.len()
    }
}

fn render(mesh: &Mesh, yaw: f32, pitch: f32) -> ColorImage {
    project::<WIDTH, HEIGHT>(mesh, yaw, pitch)
}

pub(in crate::app) fn thumbnail(mesh: &Mesh) -> ColorImage {
    let view = View::default();
    project::<168, 108>(mesh, view.yaw, view.pitch)
}

// 正交投影后按三角形的重心坐标插值深度和 UV。未索引的 glTF 直接使用顶点顺序。
fn project<const WIDTH: usize, const HEIGHT: usize>(
    mesh: &Mesh,
    yaw: f32,
    pitch: f32,
) -> ColorImage {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let mut bounds = egui::Rect::NOTHING;
    let mut points: Vec<_> = mesh
        .positions
        .iter()
        .map(|&[x, y, z]| {
            let (x, z) = (cy * x + sy * z, cy * z - sy * x);
            let p = egui::pos2(x, sp * z - cp * y);
            bounds.extend_with(p);
            (p, sp * y + cp * z)
        })
        .collect();
    let mut image = ColorImage::new([WIDTH, HEIGHT], FIELD);
    if !bounds.is_finite() {
        return image;
    }
    let middle = egui::pos2(WIDTH as f32 / 2., HEIGHT as f32 / 2.);
    let scale = 0.86 * (WIDTH as f32 / bounds.width()).min(HEIGHT as f32 / bounds.height());
    if !scale.is_finite() {
        return image;
    }
    for (point, z) in &mut points {
        *point = middle + (*point - bounds.center()) * scale;
        *z *= scale;
    }
    let mut depth = vec![f32::NEG_INFINITY; WIDTH * HEIGHT];
    let index = |i: usize| mesh.indices.get(i).map_or(i, |&v| v as usize);
    let cross = |a: egui::Vec2, b: egui::Vec2| a.x * b.y - a.y * b.x;
    for i in (0..corners(mesh)).step_by(3) {
        let ids = [index(i), index(i + 1), index(i + 2)];
        let [(a, za), (b, zb), (c, zc)] = ids.map(|id| points[id]);
        let e = b - a;
        let f = c - a;
        let area = cross(e, f);
        if area.abs() < 1e-5 {
            continue;
        }
        let nx = e.y * (zc - za) - f.y * (zb - za);
        let ny = f.x * (zb - za) - e.x * (zc - za);
        let n = (nx * nx + ny * ny + area * area).sqrt();
        let light = 0.48 + 0.5 * ((area * 0.69 - ny * 0.66 - nx * 0.29) / n).abs();
        let uv = ids.map(|id| mesh.uvs.get(id).copied().unwrap_or_default());
        let min = a.min(b).min(c);
        let max = a.max(b).max(c);
        for y in min.y as usize..(max.y.ceil() as usize).min(HEIGHT) {
            for x in min.x as usize..(max.x.ceil() as usize).min(WIDTH) {
                let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5) - a;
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
                image.pixels[offset] = Color32::from_rgb(r, g, b);
            }
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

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
                .pixels
                .iter()
                .filter(|p| p.r() > p.b().saturating_add(40))
                .count()
                > 1000
        );
        assert!(
            first
                .pixels
                .iter()
                .zip(&rotated.pixels)
                .filter(|(a, b)| a != b)
                .count()
                > 1000
        );
    }

    #[test]
    fn indexing_order_does_not_change_visible_cube_faces() {
        let mut cube = Mesh::cube();
        let first = render(&cube, 0.4, 0.15);
        assert_ne!(first.pixels[WIDTH * (HEIGHT / 2) + WIDTH / 2], FIELD);
        cube.indices = cube
            .indices
            .chunks_exact(3)
            .rev()
            .flatten()
            .copied()
            .collect();
        assert_eq!(first.pixels, render(&cube, 0.4, 0.15).pixels);
    }
}
