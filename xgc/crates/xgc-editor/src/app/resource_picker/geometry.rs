//! 选择器在本地采样剪辑，复用拾取的形变和蒙皮。资源缩略图固定使用静止姿态。
use super::{BLUE, FIELD, INK, MUTED};
use eframe::egui::{self, vec2, Color32, ColorImage, TextureHandle, Ui};
use xgc_base::EntityId;
use xgc_render::{model_matrix, transform_point, Bounds, Mesh};
use xgc_world::GlobalTransform;
mod timeline;

const WIDTH: usize = 336;
const HEIGHT: usize = 216;

pub(super) struct View {
    yaw: f32,
    pitch: f32,
    texture: Option<TextureHandle>,
    timeline: timeline::Timeline,
    dimensions: Option<Dimensions>,
    stale: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Target {
    pub id: EntityId,
    pub pose: Option<GlobalTransform>,
}

struct Dimensions {
    local: Bounds,
    target: Option<(Target, Bounds)>,
    pixels_per_meter: f32,
    failed: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            yaw: -0.57,
            pitch: 0.32,
            texture: None,
            timeline: Default::default(),
            dimensions: None,
            stale: true,
        }
    }
}

fn bounds(mesh: &Mesh, points: &[[f32; 3]]) -> Bounds {
    let mut bounds = Bounds::EMPTY;
    for i in 0..corners(mesh) {
        let index = mesh.indices.get(i).map_or(i, |v| *v as usize);
        bounds.union_point(points[index]);
    }
    bounds
}

fn size_label(ui: &mut Ui, name: &str, bounds: Bounds) {
    let size = std::array::from_fn::<_, 3, _>(|i| bounds.max[i] - bounds.min[i]);
    if size.iter().any(|s| !s.is_finite()) {
        ui.colored_label(MUTED, "Size unavailable");
        return;
    }
    let [x, y, z] = size;
    let caption = if size.iter().any(|s| *s > 0. && *s < 0.01) {
        format!(
            "{name}   {:.2} × {:.2} × {:.2} mm",
            x * 1000.,
            y * 1000.,
            z * 1000.
        )
    } else {
        format!("{name}   {x:.2} × {y:.2} × {z:.2} m")
    };
    ui.add(egui::Label::new(&caption).truncate())
        .on_hover_text(format!(
            "{caption}\nX × Y × Z at the displayed pose. Target includes world rotation and scale."
        ));
}

impl View {
    pub(super) fn pause(&mut self) {
        self.timeline.pause();
    }

    fn update(&mut self, ui: &Ui, mesh: &Mesh, target: Option<Target>) {
        let sample = self.timeline.sample(mesh);
        let sampled = mesh.preview_positions(sample);
        let failed = sampled.is_none();
        let raw = sampled.unwrap_or_else(|| std::borrow::Cow::Borrowed(&mesh.positions));
        let local = bounds(mesh, &raw);
        let mut points = raw;
        if let Some(mut pose) = target.and_then(|t| t.pose) {
            pose.position = [0.; 3];
            let matrix = model_matrix(&pose);
            for p in points.to_mut() {
                let [x, y, z, _] = transform_point(matrix, [p[0], p[1], p[2], 1.]);
                *p = [x, y, z];
            }
        }
        let (image, scale) = project::<WIDTH, HEIGHT>(mesh, &points, self.yaw, self.pitch);
        self.dimensions = Some(Dimensions {
            local,
            target: target.map(|t| (t, bounds(mesh, &points))),
            pixels_per_meter: scale * 0.5,
            failed,
        });
        if let Some(texture) = &mut self.texture {
            texture.set(image, egui::TextureOptions::LINEAR);
        } else {
            self.texture = Some(ui.ctx().load_texture(
                "mesh-preview",
                image,
                egui::TextureOptions::LINEAR,
            ));
        }
        self.stale = false;
    }

    pub fn draw(&mut self, ui: &mut Ui, mesh: &Mesh, path: &str, target: Option<Target>) {
        let animated = mesh
            .animations
            .as_ref()
            .is_some_and(|a| !a.clips.is_empty());
        if animated {
            self.stale |= self.timeline.draw(ui, mesh);
        }
        ui.horizontal(|ui| {
            let (rect, res) = ui.allocate_exact_size(
                vec2(WIDTH as f32 / 2., HEIGHT as f32 / 2.),
                egui::Sense::drag(),
            );
            let drag = res.drag_delta();
            if drag != egui::Vec2::ZERO {
                self.yaw += drag.x * 0.018;
                self.pitch = (self.pitch + drag.y * 0.018).clamp(-1.55, 1.55);
                self.stale = true;
            }
            if self.stale || self.dimensions.as_ref().and_then(|d| d.target.map(|v| v.0)) != target
            {
                self.update(ui, mesh, target);
            }
            ui.painter().image(
                self.texture.as_ref().unwrap().id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
            let d = self.dimensions.as_ref().unwrap();
            ruler(ui, rect, d.pixels_per_meter);
            res.on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text("Drag with the left mouse button to rotate");
            ui.vertical(|ui| {
                ui.colored_label(BLUE, "Drag to orbit");
                size_label(ui, "Mesh", d.local);
                if let Some((t, bounds)) = d.target {
                    if t.pose.is_some() {
                        size_label(ui, &format!("#{}", t.id), bounds);
                    } else {
                        ui.colored_label(MUTED, "Missing world transform");
                    }
                }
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
                if d.failed {
                    ui.colored_label(MUTED, "Clip unavailable. Showing rest pose.");
                } else if path == "builtin://capsule" {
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

// 在当前正交投影下取 1、2、5 倍的整刻度。缩放和轨道变化后长度必须跟图像同步。
fn ruler(ui: &Ui, rect: egui::Rect, scale: f32) {
    if !scale.is_finite() || scale <= 0. {
        return;
    }
    let limit = 56. / scale;
    let base = 10f32.powf(limit.log10().floor());
    let meters = base
        * if limit >= 5. * base {
            5.
        } else if limit >= 2. * base {
            2.
        } else {
            1.
        };
    if !meters.is_finite() || meters <= 0. {
        return;
    }
    let label = if meters < 0.01 {
        format!("{:.2} mm", meters * 1000.)
    } else if meters < 1. {
        format!("{:.0} cm", meters * 100.)
    } else {
        format!("{meters:.0} m")
    };
    let a = rect.left_bottom() + vec2(7., -9.);
    let b = a + vec2(meters * scale, 0.);
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let stroke = egui::Stroke::new(1.5, INK);
    p.rect_filled(
        egui::Rect::from_min_max(a - vec2(4., 10.), b + vec2(54., 9.)),
        2.,
        FIELD.gamma_multiply(0.90),
    );
    for point in [a, b] {
        p.line_segment([point - vec2(0., 3.), point + vec2(0., 3.)], stroke);
    }
    p.line_segment([a, b], stroke);
    p.text(
        b + vec2(6., -1.),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(11.),
        INK,
    );
}

fn corners(mesh: &Mesh) -> usize {
    if mesh.indices.is_empty() {
        mesh.positions.len()
    } else {
        mesh.indices.len()
    }
}

#[cfg(test)]
fn render(mesh: &Mesh, yaw: f32, pitch: f32) -> ColorImage {
    project::<WIDTH, HEIGHT>(mesh, &mesh.positions, yaw, pitch).0
}

pub(in crate::app) fn clip_image(
    mesh: &Mesh,
    clip: &str,
    time: f32,
    yaw: f32,
) -> Option<ColorImage> {
    let vertices = mesh.preview_positions(Some((clip, time)))?;
    Some(project::<WIDTH, HEIGHT>(mesh, &vertices, yaw, 0.26).0)
}

pub(in crate::app) fn thumbnail(mesh: &Mesh) -> ColorImage {
    let view = View::default();
    project::<168, 108>(mesh, &mesh.positions, view.yaw, view.pitch).0
}

// 正交投影后按三角形的重心坐标插值深度和 UV。未索引的 glTF 直接使用顶点顺序。
fn project<const WIDTH: usize, const HEIGHT: usize>(
    mesh: &Mesh,
    vertices: &[[f32; 3]],
    yaw: f32,
    pitch: f32,
) -> (ColorImage, f32) {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let mut bounds = egui::Rect::NOTHING;
    let mut points: Vec<_> = vertices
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
        return (image, 0.);
    }
    let middle = egui::pos2(WIDTH as f32 / 2., HEIGHT as f32 / 2.);
    let scale = 0.86 * (WIDTH as f32 / bounds.width()).min(HEIGHT as f32 / bounds.height());
    if !scale.is_finite() {
        return (image, 0.);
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
    (image, scale)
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
