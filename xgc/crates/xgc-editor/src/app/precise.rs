//! 精确放置指定实例根的世界位置。悬浮工具不挤占当前视口，只有显式停靠才改变布局。
use super::{placement::Prepared, theme::*, windows::Tab, EditorApp};
use eframe::egui::{self, Ui};
use xgc_render::Mat4;

pub(super) struct Precise {
    pub path: String,
    pub xyz: [String; 3],
    pub floating: bool,
    manual: bool,
    preview: Option<Prepared>,
    error: Option<String>,
}

impl Default for Precise {
    fn default() -> Self {
        Self {
            path: String::new(),
            xyz: [0.; 3].map(|v| v.to_string()),
            floating: false,
            manual: false,
            preview: None,
            error: None,
        }
    }
}

impl Precise {
    pub(super) fn clear_preview(&mut self) {
        self.preview = None;
        self.error = None;
    }

    pub(super) fn select(&mut self, path: &str) {
        // 暂时定位、浏览其他资源时保留手工输入，只有明确指定 XYZ 才换掉草稿路径。
        if !self.manual {
            self.clear_preview();
            self.path = path.to_owned();
        }
    }

    fn position(&self) -> Option<[f32; 3]> {
        let [x, y, z] = self
            .xyz
            .each_ref()
            .map(|s| s.trim().parse::<f32>().ok().filter(|v| v.is_finite()));
        Some([x?, y?, z?])
    }
}

impl EditorApp<'_> {
    pub(super) fn precise_open(&self) -> bool {
        !self.immersive
            && (self.windows.visible(Tab::Placement)
                || self.precise.floating && !self.windows.maximized())
    }

    pub(super) fn close_precise(&mut self) {
        self.windows.close(Tab::Placement);
        self.precise.floating = false;
        self.precise.clear_preview();
    }

    pub(super) fn open_precise(&mut self, path: Option<String>) {
        if !self.name_ready() {
            return;
        }
        self.placement = None;
        self.immersive = false;
        self.windows.restore();
        let tool = &mut self.precise;
        if let Some(path) = path {
            tool.manual = false;
            tool.select(&path);
        }
        if self.windows.docked(Tab::Placement) {
            self.open_tab(Tab::Placement);
        } else {
            self.precise.floating = true;
        }
        if !self.precise.path.trim().is_empty()
            && self.precise.preview.is_none()
            && !self.state.is_playing()
        {
            self.preview_precise();
        }
    }

    fn preview_precise(&mut self) {
        self.placement = None;
        self.precise.clear_preview();
        match self.prepare_placement(self.precise.path.trim().to_owned()) {
            Ok(item) => self.precise.preview = Some(item),
            Err(reason) => {
                self.status = Some(reason.to_owned());
                self.precise.error = Some(reason.to_owned());
            }
        }
    }

    pub(super) fn paint_precise_preview(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        view: Mat4,
    ) -> bool {
        if !self.precise_open()
            || self.prompt.is_some()
            || self.windows.exporting()
            || self.pending_name()
        {
            return false;
        }
        let (Some(item), Some(root)) = (&self.precise.preview, self.precise.position()) else {
            return false;
        };
        item.paint_root(painter, rect, view, root);
        true
    }

    pub(super) fn floating_precise(&mut self, ctx: &egui::Context) {
        if !self.precise.floating || !self.precise_open() {
            return;
        }
        let mut open = true;
        egui::Window::new("Prefab Placement")
            .id(egui::Id::new("prefab-placement"))
            .open(&mut open)
            .default_pos(egui::pos2(16., ctx.screen_rect().bottom() - 293.))
            .default_width(456.)
            .min_width(412.)
            .resizable([true, false])
            .collapsible(false)
            .show(ctx, |ui| self.precise_controls(ui, true));
        if !open {
            self.close_precise();
        }
    }

    pub(super) fn precise_controls(&mut self, ui: &mut Ui, floating: bool) {
        let mut change = None;
        ui.horizontal(|ui| {
            icon(ui, Icon::Layers, BLUE);
            ui.strong("World position");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if floating {
                    if ui.button("Dock Right").clicked() {
                        change = Some(Some(true));
                    }
                    if ui.button("Dock Bottom").clicked() {
                        change = Some(Some(false));
                    }
                } else if ui.button("Float").clicked() {
                    change = Some(None);
                }
            });
        });
        if let Some(target) = change {
            self.precise.floating = target.is_none();
            if let Some(right) = target {
                self.windows.dock_placement(right);
            } else {
                self.windows.close(Tab::Placement);
            }
            ui.ctx().request_repaint();
            return;
        }
        if self.state.is_playing() || self.windows.exporting() || self.hud.is_some() {
            ui.colored_label(
                GOLD,
                "Return to Scene in Edit mode before placing a prefab.",
            );
            return;
        }
        if floating {
            self.precise_fields(ui);
        } else {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| self.precise_fields(ui));
        }
    }

    fn precise_fields(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Prefab");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.precise.path)
                        .desired_width((ui.available_width() - 85.).clamp(155., 620.))
                        .hint_text("Asset path or GUID"),
                )
                .changed()
            {
                self.precise.manual = !self.precise.path.is_empty();
                self.precise.clear_preview();
            }
            if ui
                .add_enabled(
                    !self.precise.path.trim().is_empty(),
                    egui::Button::new("Preview"),
                )
                .clicked()
            {
                self.preview_precise();
            }
        });
        ui.horizontal(|ui| {
            let width = ((ui.available_width() - 100.) / 3.).clamp(60., 135.);
            for (index, value) in self.precise.xyz.iter_mut().enumerate() {
                ui.colored_label(AXES[index], ["X", "Y", "Z"][index]);
                ui.add(egui::TextEdit::singleline(value).desired_width(width))
                    .on_hover_text("Root coordinate in meters");
            }
        });
        ui.horizontal_wrapped(|ui| {
            let selected = self
                .state
                .selected()
                .and_then(|id| self.state.entity_position(id).map(|pos| (id, pos)));
            if let Some((id, pos)) = selected {
                if ui
                    .button(format!("Use #{id}"))
                    .on_hover_text("Copy the selected world position")
                    .clicked()
                {
                    self.precise.xyz = pos.map(|v| v.to_string());
                }
            }
            if ui.button("Origin").clicked() {
                self.precise.xyz = [0.; 3].map(|v| v.to_string());
            }
            ui.colored_label(MUTED, "Root in meters. No snapping or surface offset.");
        });
        let position = self.precise.position();
        if let Some(error) = &self.precise.error {
            ui.colored_label(GOLD, error);
        } else if position.is_none() {
            ui.colored_label(GOLD, "Enter a finite number for each coordinate.");
        } else if let Some(item) = &self.precise.preview {
            ui.colored_label(BLUE, item.dimensions());
        } else {
            ui.colored_label(
                MUTED,
                "Choose XYZ on a prefab or enter its path and click Preview.",
            );
        }
        ui.horizontal(|ui| {
            let ready = self.precise.preview.is_some() && position.is_some();
            let place = ui
                .add_enabled_ui(ready, |ui| {
                    tool(ui, Icon::Layers, "Place at XYZ", INK, ready)
                })
                .inner
                .clicked();
            if tool(ui, Icon::Close, "Cancel", MUTED, false).clicked() {
                self.close_precise();
            } else if place && self.name_ready() {
                let item = self.precise.preview.take().expect("Preview checked");
                match self.place_prepared(&item, position.expect("Coordinates checked")) {
                    Ok(status) => {
                        self.status = Some(status);
                        self.close_precise();
                    }
                    Err(err) => {
                        self.precise.error = Some(err.clone());
                        self.status = Some(err);
                    }
                }
            }
        });
    }
}
