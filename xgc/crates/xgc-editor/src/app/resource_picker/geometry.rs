//! 选择器在本地采样剪辑，复用拾取的形变和蒙皮。资源缩略图固定使用静止姿态。
use super::{BLUE, FIELD, INK, MUTED};
use crate::assets_ops::geometry::{
    bounds, corners, project, DEFAULT_PITCH, DEFAULT_YAW, HEIGHT, WIDTH,
};
use eframe::egui::{self, vec2, Color32, TextureHandle, Ui};
use xgc_base::EntityId;
use xgc_render::{model_matrix, transform_point, Bounds, Mesh};
use xgc_world::GlobalTransform;
mod timeline;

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
            yaw: DEFAULT_YAW,
            pitch: DEFAULT_PITCH,
            texture: None,
            timeline: Default::default(),
            dimensions: None,
            stale: true,
        }
    }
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
        let image = crate::app::assets_panel::mesh_image(&image);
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
