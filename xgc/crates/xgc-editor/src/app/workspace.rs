//! 窗口与离屏截图共用面板顺序、约束、命令与视口矩形。
use super::{theme::*, EditorApp, GizmoMode};
use eframe::egui::{self, vec2, Align, Frame, Layout, Margin, RichText, Ui};

impl EditorApp<'_> {
    pub(super) fn content_visible(&self, ctx: &egui::Context) -> bool {
        !self.immersive
            && self
                .content_open
                .unwrap_or_else(|| ctx.screen_rect().height() >= 800.)
    }

    pub(super) fn workspace(
        &mut self,
        ctx: &egui::Context,
        canvas: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let frame = |fill, x, y| {
            Frame::none()
                .fill(fill)
                .inner_margin(Margin::symmetric(x, y))
        };
        egui::TopBottomPanel::top("scene-tabs")
            .frame(frame(BASE, 10., 3.))
            .show(ctx, |ui| self.scenes_bar(ui));
        egui::TopBottomPanel::top("xgc-toolbar")
            .frame(frame(BAR, 8., 2.))
            .show(ctx, |ui| self.toolbar(ui));
        egui::TopBottomPanel::bottom("xgc-status")
            .frame(frame(BASE, 8., 1.))
            .show(ctx, |ui| self.footer(ui));
        if !self.immersive {
            let width = ctx.screen_rect().width();
            egui::SidePanel::right("xgc-inspector")
                .frame(frame(PANEL, 9., 6.))
                .default_width((width * 0.255).clamp(330., 412.))
                .width_range(294.0..=(width * 0.38).max(310.))
                .show(ctx, |ui| {
                    ui.set_min_width(ui.available_width());
                    self.inspector(ui);
                });
            if self.content_visible(ctx) && self.state.project_root().is_some() {
                egui::TopBottomPanel::bottom("content")
                    .frame(frame(PANEL, 9., 5.))
                    .resizable(true)
                    .height_range(140.0..=(ctx.available_rect().height() * 0.55).max(145.))
                    .default_height(145.)
                    .show(ctx, |ui| self.assets_panel(ui));
            }
            egui::SidePanel::left("xgc-hierarchy")
                .frame(frame(PANEL, 8., 6.))
                .default_width((width * 0.174).clamp(212., 292.))
                .width_range(176.0..=(width * 0.28).max(190.))
                .show(ctx, |ui| self.hierarchy(ui));
        }
        egui::CentralPanel::default()
            .frame(Frame::none().fill(BASE))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                frame(PANEL, 6., 4.).show(ui, |ui| self.viewport_bar(ui));
                canvas(self, ui);
            });
    }

    fn scenes_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_height(30.);
            icon(ui, Icon::Cube, BLUE);
            ui.label(RichText::new("XGC").strong().size(16.));
            ui.add_space(8.);
            ui.separator();
            let project = self.state.project_name().unwrap_or("Standalone");
            let room = ui.available_width();
            let mut open = None;
            let current = self.state.current_scene();
            if self.state.scenes().len() == 0 {
                let name = self
                    .state
                    .path()
                    .and_then(|p| p.file_stem())
                    .and_then(|s| s.to_str())
                    .unwrap_or("Untitled");
                ui.add(egui::Label::new(name).truncate());
            } else {
                ui.allocate_ui(vec2((room - 172.).max(90.), 30.), |ui| {
                    egui::ScrollArea::horizontal()
                        .id_salt("scenes")
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.set_height(28.);
                                for path in self.state.scenes() {
                                    let name = std::path::Path::new(path)
                                        .file_stem()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or(path);
                                    let active = current == Some(path);
                                    let tab = tool(
                                        ui,
                                        Icon::Layers,
                                        name,
                                        if active { GOLD } else { MUTED },
                                        active,
                                    )
                                    .on_hover_text(path);
                                    if tab.clicked() && !active {
                                        open = Some(path.to_owned());
                                    }
                                }
                            });
                        });
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(project).color(MUTED)).truncate())
                    .on_hover_text(project);
                icon(ui, Icon::Folder, GOLD);
            });
            if let Some(path) = open {
                self.status = Some(match self.state.open_scene(&path) {
                    Ok(()) => {
                        self.object_query.clear();
                        self.field_query.clear();
                        self.tree = Default::default();
                        self.last_selection = None;
                        self.gizmo = None;
                        self.orbit = super::navigation::Orbit::from_world(self.state.world());
                        if let Some(v) = &mut self.viewport {
                            v.renderer.reset_taa_history();
                        }
                        format!("已打开场景 {path}")
                    }
                    Err(err) => err,
                });
            }
        });
    }

    fn footer(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if self.state.project_root().is_some() {
                if tool(
                    ui,
                    Icon::Folder,
                    "Content Browser",
                    GOLD,
                    self.content_visible(ui.ctx()),
                )
                .on_hover_text("折叠或展开项目资源   Ctrl+Space")
                .clicked()
                {
                    self.content_open = Some(!self.content_visible(ui.ctx()));
                    self.immersive = false;
                }
                ui.separator();
            }
            let (mode, color) = if self.state.is_paused() {
                ("PAUSED", GOLD)
            } else if self.state.is_playing() {
                ("PLAY", GREEN)
            } else {
                ("EDIT", BLUE)
            };
            ui.colored_label(color, mode);
            ui.separator();
            let path = self.state.path().map(|p| p.to_string_lossy());
            let text = self
                .status
                .as_deref()
                .or(self.state.current_scene())
                .or(path.as_deref())
                .unwrap_or("Untitled");
            let room = (ui.available_width() - 200.).max(50.);
            ui.allocate_ui(vec2(room, 24.), |ui| {
                ui.add(egui::Label::new(RichText::new(text).color(MUTED)).truncate())
                    .on_hover_text(text);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.state.is_dirty() {
                    ui.colored_label(GOLD, "Unsaved");
                } else {
                    ui.colored_label(MUTED, "No changes");
                }
                ui.separator();
                ui.colored_label(MUTED, format!("{} objects", self.state.world().len()));
            });
        });
    }

    fn viewport_bar(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() >= 580.;
        let small = ui.available_width() < 400.;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.set_height(28.);
            if !small {
                if tool(
                    ui,
                    Icon::Camera,
                    if self.state.is_playing() {
                        "Game"
                    } else {
                        "Perspective"
                    },
                    MUTED,
                    false,
                )
                .on_hover_text("恢复初始视角   Home")
                .clicked()
                    && !self.state.is_playing()
                {
                    self.orbit = super::navigation::Orbit::from_world(self.state.world());
                }
                ui.separator();
            }
            ui.add_enabled_ui(!self.state.is_playing(), |ui| {
                for (mode, symbol, label, hint) in [
                    (GizmoMode::Translate, Icon::Move, "Move", "移动   W"),
                    (GizmoMode::Rotate, Icon::Rotate, "Rotate", "旋转   E"),
                    (GizmoMode::Scale, Icon::Scale, "Scale", "缩放   R"),
                ] {
                    if tool(
                        ui,
                        symbol,
                        if wide { label } else { "" },
                        INK,
                        self.gizmo_mode == mode,
                    )
                    .on_hover_text(hint)
                    .clicked()
                    {
                        self.gizmo_mode = mode;
                    }
                }
                ui.separator();
                if tool(ui, Icon::Snap, "", INK, self.snap)
                    .on_hover_text("切换吸附")
                    .clicked()
                {
                    self.snap = !self.snap;
                }
                let (step, suffix) = match self.gizmo_mode {
                    GizmoMode::Translate => (&mut self.grid, " m"),
                    GizmoMode::Rotate => (&mut self.angle_step, "°"),
                    GizmoMode::Scale => (&mut self.scale_step, "×"),
                };
                ui.add_enabled(
                    self.snap,
                    egui::DragValue::new(step)
                        .range(0.01..=180.)
                        .speed(0.05)
                        .suffix(suffix),
                )
                .on_hover_text("调整当前工具的吸附步长");
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Full, "", INK, self.immersive)
                    .on_hover_text("切换最大化视口   F11")
                    .clicked()
                {
                    self.immersive = !self.immersive;
                }
                if ui
                    .add_enabled_ui(
                        self.state.selected().is_some() && !self.state.is_playing(),
                        |ui| tool(ui, Icon::Focus, "", INK, false),
                    )
                    .inner
                    .on_hover_text("聚焦所选实体   F")
                    .clicked()
                {
                    self.focus_selection();
                }
            });
        });
    }
}
