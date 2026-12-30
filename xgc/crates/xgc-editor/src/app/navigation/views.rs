//! 角轴的画面与点击使用同一套投影。网格只在 Scene 绘制，原点与世界吸附对齐。
use super::{egui, Orbit};
use crate::app::{theme::*, wire};
use egui::{Color32, Pos2, Rect, Stroke, Vec2};
use xgc_render::{transform_point, Mat4, SceneShading};

const MODES: [(SceneShading, &str, &str); 6] = [
    (
        SceneShading::Lit,
        "Lit",
        "Scene lighting, particles and post-processing",
    ),
    (
        SceneShading::BaseColor,
        "Base Color",
        "Texture and tint before lighting",
    ),
    (
        SceneShading::Normals,
        "Normals",
        "World-space normals encoded as RGB",
    ),
    (
        SceneShading::UvChecker,
        "UV Checker",
        "Eight checks per UV unit on each axis",
    ),
    (
        SceneShading::Metallic,
        "Metallic",
        "Black for dielectric, white for metal",
    ),
    (
        SceneShading::Roughness,
        "Roughness",
        "Shading roughness from smooth to rough",
    ),
];

#[derive(Default, Clone, Copy)]
pub(super) struct Grid {
    visible: bool,
    normal: Option<usize>,
}

#[derive(Clone, Copy)]
struct Compass {
    center: Pos2,
    points: [Vec2; 3],
}

impl Compass {
    fn target(self, p: Pos2) -> Option<(usize, f32)> {
        let mut best = None;
        let mut d = 13.;
        for (i, v) in self.points.into_iter().enumerate() {
            if v.length() < 15. {
                continue;
            }
            for sign in [1., -1.] {
                let dist = p.distance(self.center + v * sign);
                if dist < d {
                    best = Some((i, sign));
                    d = dist;
                }
            }
        }
        best
    }
}

impl Orbit {
    pub(in crate::app) fn view_menu(
        &mut self,
        ui: &mut egui::Ui,
        world: &xgc_world::World,
        step: f32,
    ) -> Option<crate::app::windows::Tab> {
        let mut open = None;
        ui.menu_button("View", |ui| {
            ui.set_min_width(190.);
            if ui.button("Reset View    Home").clicked() {
                self.reset(world);
                ui.close_menu();
            }
            if ui
                .button(if self.pose.ortho {
                    "Use Perspective"
                } else {
                    "Use Orthographic"
                })
                .clicked()
            {
                self.toggle_projection();
                ui.close_menu();
            }
            if ui
                .add_enabled(self.has_previous(), egui::Button::new("Back    Alt+Left"))
                .clicked()
            {
                self.revisit(false);
                ui.close_menu();
            }
            if ui
                .add_enabled(self.has_next(), egui::Button::new("Forward    Alt+Right"))
                .clicked()
            {
                self.revisit(true);
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Lighting").clicked() {
                open = Some(crate::app::windows::Tab::Lighting);
                ui.close_menu();
            }
            ui.label("Shading");
            for pair in MODES.chunks(2) {
                ui.horizontal(|ui| {
                    for &(mode, name, hint) in pair {
                        if ui
                            .add_sized(
                                [96., 24.],
                                egui::SelectableLabel::new(self.shading == mode, name),
                            )
                            .on_hover_text(hint)
                            .clicked()
                        {
                            self.shading = mode;
                            ui.close_menu();
                        }
                    }
                });
            }
            ui.separator();
            ui.label("Align View");
            for (sign, axes) in [
                (1., [("Right", 0), ("Top", 1), ("Front", 2)]),
                (-1., [("Left", 0), ("Bottom", 1), ("Back (-Z)", 2)]),
            ] {
                ui.horizontal(|ui| {
                    for (name, axis) in axes {
                        if ui
                            .add_sized([60., 24.], egui::Button::new(name).fill(BAR))
                            .clicked()
                        {
                            self.align(axis, sign);
                            ui.close_menu();
                        }
                    }
                });
            }
            ui.separator();
            if ui
                .checkbox(&mut self.grid.visible, "Show Grid")
                .on_hover_text(format!(
                    "World origin, {step} m intervals. Distant lines are grouped."
                ))
                .clicked()
            {
                ui.close_menu();
            }
            for (label, normal) in [
                ("Automatic", None),
                ("Ground (XZ)", Some(1)),
                ("Front (XY)", Some(2)),
                ("Side (YZ)", Some(0)),
            ] {
                if ui
                    .selectable_value(&mut self.grid.normal, normal, label)
                    .clicked()
                {
                    self.grid.visible = true;
                    ui.close_menu();
                }
            }
        });
        open
    }

    fn compass(&self, rect: Rect) -> Option<Compass> {
        if rect.width() < 160. || rect.height() < 132. {
            return None;
        }
        let center = rect.left_bottom() + egui::vec2(54., -54.);
        let [right, up, _] = self.axes();
        let points = std::array::from_fn(|i| egui::vec2(right[i], -up[i]) * 35.);
        Some(Compass { center, points })
    }

    pub(in crate::app) fn compass_input(&mut self, response: &egui::Response) -> bool {
        let Some(widget) = self.compass(response.rect) else {
            return false;
        };
        let inside = |p: Pos2| p.distance(widget.center) <= 48.;
        // 原生窗口可能在同一帧松开并移出。此时 hover_pos 已清空，仍由释放坐标决定归属。
        if response.clicked() {
            if let Some(p) = response
                .ctx
                .input(crate::app::clicks::primary_release)
                .filter(|&p| inside(p))
            {
                if let Some((axis, sign)) = widget.target(p) {
                    self.align(axis, sign);
                } else {
                    self.toggle_projection();
                }
                response.ctx.request_repaint();
                return true;
            }
            return false;
        }
        let over = response.hover_pos().is_some_and(inside);
        let pressed = response
            .ctx
            .input(|i| i.pointer.press_origin().is_some_and(inside));
        if !over && !pressed {
            return false;
        }
        if over {
            let help = response.hover_pos().and_then(|p| widget.target(p)).map_or(
                "Switch projection",
                |(axis, sign)| {
                    if sign > 0. {
                        ["Right view", "Top view", "Front view"][axis]
                    } else {
                        ["Left view", "Bottom view", "Back view"][axis]
                    }
                },
            );
            response
                .clone()
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text_at_pointer(help);
        }
        true
    }

    pub(in crate::app) fn draw_compass(&self, p: &egui::Painter, rect: Rect) {
        let Some(compass) = self.compass(rect) else {
            return;
        };
        let center = compass.center;
        if self.shading != SceneShading::Lit && rect.width() >= 220. {
            let label = MODES.iter().find(|m| m.0 == self.shading).unwrap().1;
            let pos = center + egui::vec2(107., 30.);
            p.rect_filled(
                Rect::from_center_size(pos, egui::vec2(102., 24.)),
                4.,
                Color32::from_black_alpha(205),
            );
            p.text(
                pos,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(14.),
                INK,
            );
        }
        let hover = p
            .ctx()
            .pointer_hover_pos()
            .and_then(|pos| compass.target(pos));
        p.circle_filled(center, 47., Color32::from_black_alpha(169));
        for (i, v) in compass.points.into_iter().enumerate() {
            if v.length() < 15. {
                continue;
            }
            p.line_segment([center - v, center + v], Stroke::new(1.5, AXES[i]));
            p.circle_filled(
                center - v,
                if hover == Some((i, -1.)) { 7. } else { 4. },
                AXES[i],
            );
        }
        p.rect_filled(Rect::from_center_size(center, Vec2::splat(11.)), 2., INK);
        for (i, v) in compass.points.into_iter().enumerate() {
            if v.length() < 15. {
                continue;
            }
            let color = if hover == Some((i, 1.)) {
                GOLD
            } else {
                AXES[i]
            };
            p.circle_filled(center + v, 10., color);
            p.text(
                center + v,
                egui::Align2::CENTER_CENTER,
                ["X", "Y", "Z"][i],
                egui::FontId::monospace(14.),
                BASE,
            );
        }
    }

    pub(in crate::app) fn draw_grid(&self, p: &egui::Painter, rect: Rect, view: Mat4, step: f32) {
        if !self.grid.visible {
            return;
        }
        let back = self.axes()[2];
        let n = self.grid.normal.unwrap_or_else(|| {
            if self.pose.ortho {
                (0..3)
                    .max_by(|&i, &j| back[i].abs().total_cmp(&back[j].abs()))
                    .unwrap()
            } else {
                1
            }
        });
        let units = self.pose.radius * 2. * (self.pose.fov * 0.5).tan() / rect.height().max(1.);
        let spacing = step * 2_f32.powf((units * 16. / step).log2().ceil().max(0.));
        let range =
            ((rect.width().max(rect.height()) * units / spacing).ceil() as i32).clamp(8, 120);
        for (along, across) in [((n + 1) % 3, (n + 2) % 3), ((n + 2) % 3, (n + 1) % 3)] {
            let mid = (self.pose.center[across] / spacing).round();
            let offset = (self.pose.center[along] / spacing).round();
            for k in -range..=range {
                let index = mid + k as f32;
                let [a, b] = [-1., 1.].map(|sign| {
                    let mut pos = [0., 0., 0., 1.];
                    pos[across] = index * spacing;
                    pos[along] = (offset + sign * range as f32) * spacing;
                    transform_point(view, pos)
                });
                if let Some(segment) = wire::line(a, b, rect) {
                    let color = if index == 0. {
                        AXES[along].gamma_multiply(0.8)
                    } else if index % 5. == 0. {
                        Color32::from_black_alpha(88)
                    } else {
                        Color32::from_black_alpha(43)
                    };
                    p.line_segment(
                        segment,
                        Stroke::new(if index == 0. { 1.6 } else { 1. }, color),
                    );
                }
            }
        }
    }
}
