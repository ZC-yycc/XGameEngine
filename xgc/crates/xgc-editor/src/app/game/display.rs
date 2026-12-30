//! 游戏分辨率决定投影和 HUD 逻辑坐标。这里仅控制纹理显示、裁剪及检查线。
use super::{egui, fit_viewport, Game, Rect, Ui, BASE, GOLD, INK, MUTED};
use egui::{vec2, Pos2, Vec2};
use xgc_world::{UiElement, UiLayoutTree, World};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Zoom {
    Fit(u32),
    Pixels(u32),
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

impl Default for Zoom {
    fn default() -> Self {
        Self::Fit(100)
    }
}

#[derive(Default)]
pub(super) struct Display {
    zoom: Zoom,
    offset: Vec2,
    drag: Option<(Pos2, Vec2)>,
    safe: bool,
    layout: UiLayoutTree,
    clip: Option<Rect>,
    legend: Option<Rect>,
}

impl Game {
    pub(in crate::app) fn visible_image(&self) -> Option<Rect> {
        let image = self.image?;
        Some(self.display.clip.map_or(image, |c| image.intersect(c))).filter(|r| r.is_positive())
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
        let d = &mut self.display;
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
            d.offset = Vec2::ZERO;
            d.drag = None;
        }
    }
}
impl Display {
    pub(super) fn guide_button(&mut self, ui: &mut Ui, compact: bool) {
        let hint = "Safe Area   5% test margin on each edge\nChecks visible HUD text and controls. No device cutout data.";
        let clicked = if compact {
            super::tool(ui, super::Icon::Image, "", INK, self.safe)
        } else {
            ui.selectable_label(self.safe, "Safe Area")
        }
        .on_hover_text(hint)
        .clicked();
        if clicked {
            self.safe = !self.safe;
        }
    }

    pub(super) fn place(&mut self, ui: &Ui, area: Rect, size: [u32; 2]) -> Option<Rect> {
        // 说明总是放在图像之外。两侧不足时保留一条不可点击的状态行，避免挡住 HUD。
        let mut area = area;
        self.legend = None;
        if self.safe {
            let fit = fit_viewport(area, size)?;
            if matches!(self.zoom, Zoom::Fit(_))
                && fit.left() - area.left() >= 99.
                && area.height() >= 60.
            {
                self.legend = Some(Rect::from_min_size(
                    fit.left_top() - vec2(97., 0.),
                    vec2(95., 57.),
                ));
            } else if area.height() >= 60. {
                let strip =
                    Rect::from_min_max(egui::pos2(area.left(), area.bottom() - 22.), area.max);
                self.legend = Some(strip);
                area.max.y = strip.top();
            }
        }
        self.clip = Some(area);
        let fit = fit_viewport(area, size)?;
        let factor = match self.zoom {
            Zoom::Pixels(n) => n,
            Zoom::Fit(n) => {
                return Some(Rect::from_center_size(
                    fit.center(),
                    fit.size() * (n as f32 / 100.),
                ))
            }
        };
        let ppp = ui.ctx().pixels_per_point();
        let scaled = vec2(size[0] as f32, size[1] as f32) * (factor as f32 / ppp);
        let limit = ((scaled - area.size()) * 0.5).max(Vec2::ZERO);
        let (start, held, position) = ui.input(|i| {
            let mouse = &i.pointer;
            (
                mouse.button_pressed(egui::PointerButton::Middle),
                mouse.button_down(egui::PointerButton::Middle),
                mouse.interact_pos(),
            )
        });
        if let Some(at) = position {
            if start && ui.rect_contains_pointer(area) && !ui.memory(|m| m.any_popup_open()) {
                self.drag = Some((at, self.offset));
            }
            if let Some((origin, initial)) = self.drag {
                self.offset = initial + (at - origin);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        if !held {
            self.drag = None;
        }
        self.offset = self.offset.clamp(-limit, limit);
        // 纹素边缘必须落在物理像素边缘，奇数宽的面板和系统缩放同样适用。
        let top = area.center() + self.offset - scaled * 0.5;
        let top = egui::pos2((top.x * ppp).round() / ppp, (top.y * ppp).round() / ppp);
        Some(Rect::from_min_size(top, scaled))
    }

    pub(super) fn panning(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn guides(
        &mut self,
        painter: &egui::Painter,
        world: &World,
        size: [u32; 2],
        image: Rect,
        clip: Rect,
    ) {
        if !self.safe {
            return;
        }
        let extent = vec2(size[0] as f32, size[1] as f32);
        let canvas = Rect::from_min_size(Pos2::ZERO, extent);
        let map = egui::emath::RectTransform::from_to(canvas, image);
        let safe = canvas.shrink2((extent * 0.05).round());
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
        let mut outside = 0;
        self.layout.resolve(world, [extent.x, extent.y]);
        for (key, layout) in self.layout.resolved() {
            if !layout.visible || !world.has::<xgc_world::UiLayout>(key) {
                continue;
            }
            let Some(e) = world.get::<UiElement>(key) else {
                continue;
            };
            if !e.interactable && e.text.is_empty() {
                continue;
            }
            let r = super::hud::rect(layout.rect)
                .intersect(super::hud::rect(layout.clip))
                .intersect(canvas);
            if r.is_positive() && !safe.contains_rect(r) {
                p.rect_stroke(map.transform_rect(r), 0., (1.5, super::AXES[0]));
                outside += 1;
            }
        }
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
