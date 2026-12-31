//! 游戏分辨率决定投影和 HUD 逻辑坐标。这里仅控制纹理显示、裁剪及检查线。
use super::{egui, Game, Rect, Ui, BASE, GOLD, INK, MUTED};
use crate::game_view::{GameView, Pan, Zoom};
use egui::{vec2, Pos2};
use xgc_world::World;

fn bounds(r: Rect) -> [f32; 4] {
    [r.left(), r.top(), r.width(), r.height()]
}

impl Zoom {
    fn label(self) -> String {
        match self {
            Self::Fit(100) => "Fit".into(),
            Self::Fit(n) => format!("{n}%"),
            Self::Pixels(n) => format!("{n}:1"),
        }
    }
}

#[derive(Default)]
pub(super) struct Display {
    view: GameView,
    visible: Option<Rect>,
    legend: Option<Rect>,
}

impl Game {
    pub(in crate::app) fn visible_image(&self) -> Option<Rect> {
        self.image.and(self.display.visible)
    }

    pub(super) fn frame_controls(&mut self, ui: &mut Ui) {
        let label = |[w, h]: [u32; 2]| format!("{w} × {h}");
        let old_size = self.size;
        egui::ComboBox::from_id_salt("game-resolution")
            .width(108.)
            .height(270.)
            .selected_text(label(self.size))
            .show_ui(ui, |ui| {
                for (size, ratio) in [
                    (super::DEFAULT_UI_VIEWPORT, "16:9"),
                    ([1920, 1080], "16:9"),
                    ([1560, 720], "19.5:9"),
                    ([1024, 768], "4:3"),
                    ([720, 720], "1:1"),
                    ([768, 1024], "3:4"),
                    ([720, 1280], "9:16"),
                    ([720, 1560], "9:19.5"),
                ] {
                    let row = egui::Button::new(label(size))
                        .min_size(vec2(181., 23.))
                        .shortcut_text(ratio)
                        .frame(false)
                        .selected(self.size == size);
                    if ui.add(row).clicked() {
                        self.size = size;
                        ui.close_menu();
                    }
                }
            })
            .response
            .on_hover_text("Render resolution and HUD coordinates");
        let d = &mut self.display.view;
        let old_zoom = d.zoom;
        let scale = self.image.map_or(0., |r| {
            r.width() * ui.ctx().pixels_per_point() / self.size[0] as f32
        });
        let zoom_hint = format!("Display scale {scale:.2}×\n1:1 shows one display pixel per render pixel. Middle drag to pan.");
        egui::ComboBox::from_id_salt("game-scale")
            .width(60.)
            .height(254.)
            .selected_text(d.zoom.label())
            .show_ui(ui, |ui| {
                ui.colored_label(MUTED, "Relative to Fit");
                for n in [100, 75, 50, 25] {
                    let z = Zoom::Fit(n);
                    ui.selectable_value(&mut d.zoom, z, z.label());
                }
                ui.separator();
                ui.colored_label(MUTED, "Display pixels");
                for n in [1, 2] {
                    let z = Zoom::Pixels(n);
                    ui.selectable_value(&mut d.zoom, z, z.label());
                }
                ui.weak("Middle drag to pan");
            })
            .response
            .on_hover_text(zoom_hint);
        if self.size != old_size || old_zoom != d.zoom {
            d.reset_pan();
        }
    }
}
impl Display {
    pub(super) fn guide_button(&mut self, ui: &mut Ui, compact: bool) {
        let hint = "Safe Area   5% test margin on each edge\nChecks visible HUD text and controls. No device cutout data.";
        let clicked = if compact {
            super::tool(ui, super::Icon::Image, "", INK, self.view.safe)
        } else {
            ui.selectable_label(self.view.safe, "Safe Area")
        }
        .on_hover_text(hint)
        .clicked();
        if clicked {
            self.view.safe = !self.view.safe;
        }
    }

    pub(super) fn place(&mut self, ui: &Ui, area: Rect, size: [u32; 2]) -> Option<Rect> {
        self.visible = None;
        self.legend = None;
        let mut pan = ui.input(|i| Pan {
            position: i.pointer.interact_pos().map(|p| [p.x, p.y]),
            pressed: i.pointer.button_pressed(egui::PointerButton::Middle),
            held: i.pointer.button_down(egui::PointerButton::Middle),
        });
        pan.pressed =
            pan.pressed && ui.rect_contains_pointer(area) && !ui.memory(|m| m.any_popup_open());
        let placement = self.view.place(
            bounds(area),
            bounds(ui.clip_rect()),
            size,
            ui.ctx().pixels_per_point(),
            pan,
        )?;
        if self.view.panning() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        self.visible = Some(super::hud::rect(placement.visible));
        self.legend = placement.legend.map(super::hud::rect);
        Some(super::hud::rect(placement.image))
    }

    pub(super) fn hide(&mut self) {
        self.visible = None;
        self.legend = None;
        self.view.cancel_pan();
    }

    pub(super) fn panning(&self) -> bool {
        self.view.panning()
    }

    pub(super) fn guides(
        &mut self,
        painter: &egui::Painter,
        world: &World,
        size: [u32; 2],
        image: Rect,
        clip: Rect,
    ) {
        if !self.view.safe {
            return;
        }
        let extent = vec2(size[0] as f32, size[1] as f32);
        let canvas = Rect::from_min_size(Pos2::ZERO, extent);
        let map = egui::emath::RectTransform::from_to(canvas, image);
        let safe = super::hud::rect(GameView::safe_area(size));
        let frame = map.transform_rect(safe);
        let p = painter.with_clip_rect(clip);
        for (a, b) in [
            (image.min, egui::pos2(frame.left(), image.bottom())),
            (egui::pos2(frame.right(), image.top()), image.max),
            (egui::pos2(frame.left(), image.top()), frame.right_top()),
            (
                frame.left_bottom(),
                egui::pos2(frame.right(), image.bottom()),
            ),
        ] {
            p.rect_filled(
                Rect::from_min_max(a, b),
                0.,
                egui::Color32::from_black_alpha(92),
            );
        }
        p.rect_stroke(frame, 0., (2.5, BASE));
        p.rect_stroke(frame, 0., (1., GOLD));
        let outside = self.view.inspect_safe_area(world, size, |r| {
            p.rect_stroke(
                map.transform_rect(super::hud::rect(r)),
                0.,
                (1.5, super::AXES[0]),
            );
        });
        let Some(panel) = self.legend else {
            return;
        };
        let legend = painter.with_clip_rect(panel);
        legend.rect_filled(panel, 3., BASE);
        for (i, (line, color)) in [
            ("5% margin".to_owned(), GOLD),
            (format!("{} × {}", safe.width(), safe.height()), INK),
            (
                format!("{outside} outside"),
                if outside > 0 { super::AXES[0] } else { MUTED },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let offset = if panel.height() > 45. {
                vec2(6., 3. + i as f32 * 17.)
            } else {
                vec2(6. + i as f32 * 96., 3.)
            };
            legend.text(
                panel.left_top() + offset,
                egui::Align2::LEFT_TOP,
                line,
                egui::FontId::proportional(13.),
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::EditorApp, EditorState};
    use xgc_world::World;

    #[test]
    fn game_placement_intersects_the_parent_clip_without_rescaling() {
        let ctx = egui::Context::default();
        let mut game = Game::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let area = Rect::from_min_size(egui::pos2(10., 20.), vec2(640., 360.));
                let clip = Rect::from_min_size(egui::pos2(100., 90.), vec2(80., 120.));
                ui.set_clip_rect(clip);
                game.image = game.display.place(ui, area, [1280, 720]);
                assert_eq!(game.image, Some(area));
                assert_eq!(
                    game.visible_image(),
                    Some(clip),
                    "父区域外仍能接收 Game 输入"
                );
            });
        });
    }

    #[test]
    fn game_placement_hidden_tab_releases_a_pan_even_if_no_pointer_up_arrives() {
        let ctx = egui::Context::default();
        let mut app = EditorApp::new(EditorState::new(World::new()), Default::default());
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.game.display.view.zoom = Zoom::Pixels(2);
                let area = [10., 10., 640., 360.];
                let pan = Pan {
                    position: Some([80., 90.]),
                    pressed: true,
                    held: true,
                };
                app.game
                    .display
                    .view
                    .place(area, area, [1280, 720], 1., pan)
                    .unwrap();
                assert!(app.game.display.panning());
                app.view_layout(ui);
                assert!(app.game.image.is_none());
                assert!(!app.game.display.panning(), "关闭 Game 后平移捕获仍在");
            });
        });
    }
}
