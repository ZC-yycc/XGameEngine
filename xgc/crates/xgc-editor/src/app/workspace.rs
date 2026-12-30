//! 窗口与离屏截图共用面板顺序、约束、命令与视口矩形。
use super::{theme::*, windows::Tab, EditorApp, GizmoMode};
use eframe::egui::{self, vec2, Align, Frame, Layout, Margin, RichText, Ui};

impl EditorApp<'_> {
    pub(super) fn content_visible(&self, ctx: &egui::Context) -> bool {
        if self.windows.maximized() || self.windows.docked(Tab::Assets) {
            return !self.immersive && self.windows.visible(Tab::Assets);
        }
        !self.immersive
            && !self.windows.at_bottom()
            && (!self.home_log() || self.can_split_bottom(ctx))
            && self
                .content_open
                .unwrap_or_else(|| ctx.screen_rect().height() >= 800.)
    }

    // 打开源码时给日志让出整行，关闭详情即可回到原来的双栏和搜索状态。
    fn can_split_bottom(&self, ctx: &egui::Context) -> bool {
        ctx.screen_rect().width() >= 1200. && !self.diagnostics.has_detail()
    }

    pub(super) fn show_content(&mut self, ctx: &egui::Context) {
        self.content_open = Some(true);
        if self.windows.docked(Tab::Assets) {
            self.open_tab(Tab::Assets);
            return;
        }
        self.windows.hide_bottom();
        if self.windows.home(Tab::Log) && !self.can_split_bottom(ctx) {
            self.diagnostics.open = false;
        }
        self.immersive = false;
    }

    pub(super) fn toggle_content(&mut self, ctx: &egui::Context) {
        if self.content_visible(ctx) {
            if self.windows.visible(Tab::Assets) {
                self.windows.hide_tool(Tab::Assets);
            } else {
                self.content_open = Some(false);
            }
        } else {
            self.show_content(ctx);
        }
    }

    pub(super) fn workspace(
        &mut self,
        ctx: &egui::Context,
        canvas: impl FnOnce(&mut Self, &mut Ui),
    ) {
        super::clicks::begin(ctx);
        let was_game = self.game.active;
        self.update_drag(ctx);
        // 焦点丢失和松手可能同帧送达，甚至同帧又聚焦。必须在任何接收区处理放下之前取消。
        let interrupted = ctx.input(|i| {
            !i.focused
                || i.events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false)))
        });
        if interrupted && egui::DragAndDrop::has_any_payload(ctx) {
            egui::DragAndDrop::clear_payload(ctx);
            ctx.stop_dragging();
        }
        self.track_resize(ctx, interrupted);
        self.apply_layout_command(ctx);
        self.begin_windows(ctx);
        self.windows.poll_replay(ctx);
        if ctx.output(|o| o.num_completed_passes == 0) {
            self.stats.setup_profile(
                &mut self.state,
                self.windows.visible(Tab::Profiler)
                    && !self.windows.maximized()
                    && !self.immersive
                    && self.hud.is_none(),
            );
        }
        #[cfg(windows)]
        self.poll_export(ctx);
        if self.original_color != self.state.selected() || self.state.is_playing() {
            self.original_color = None;
        }
        let frame = |fill, x, y| {
            Frame::none()
                .fill(fill)
                .inner_margin(Margin::symmetric(x, y))
        };
        egui::TopBottomPanel::top("scene-tabs")
            .frame(frame(BASE, 10., 3.))
            .show(ctx, |ui| self.scenes_bar(ui));
        let feedback = egui::TopBottomPanel::top("xgc-toolbar")
            .frame(frame(BAR, 8., 2.))
            .show(ctx, |ui| self.toolbar(ui))
            .inner;
        if self
            .comparison
            .as_ref()
            .is_some_and(|panel| !panel.active(&self.state))
        {
            self.comparison = None;
        }
        egui::TopBottomPanel::bottom("xgc-status")
            // 第一帧就给工具按钮和上下边距留好高度，避免场景下一帧缩小 5 像素。
            .min_height(29.)
            .frame(frame(BASE, 8., 1.))
            .show(ctx, |ui| self.footer(ui));
        let panel_bounds = ctx.available_rect();
        self.sync_hud();
        self.occlusion.sync(&self.state);
        self.stats.sync(&self.state);
        if self.immersive {
            self.windows.restore();
        }
        let mut tool_edges = (false, false);
        if !self.immersive
            && !self.windows.maximized()
            && self.windows.columns(ctx.screen_rect().width())
            && !self.diagnostics.has_detail()
            && self.source_visit.is_none()
        {
            self.column_workspace(ctx);
        } else if !self.immersive && !self.windows.maximized() {
            let width = ctx.screen_rect().width();
            let show_browser = self.windows.home(Tab::Assets)
                && self.content_visible(ctx)
                && self.state.project_root().is_some();
            let show_log = self.home_log() && !self.windows.at_bottom();
            if show_log {
                egui::TopBottomPanel::bottom("play-log")
                    .frame(frame(PANEL, 9., 5.))
                    .resizable(true)
                    .height_range(164.0..=(ctx.available_rect().height() * 0.55).max(175.))
                    .default_height(225.)
                    .show(ctx, |ui| {
                        if show_browser {
                            egui::SidePanel::left("assets-beside-log")
                                .frame(
                                    egui::Frame::none()
                                        .fill(PANEL)
                                        .inner_margin(Margin::symmetric(5., 0.)),
                                )
                                .resizable(true)
                                .width_range(530.0..=(ui.available_width() - 610.).max(530.))
                                .default_width(width * 0.48)
                                .show_inside(ui, |ui| self.resident_panel(ui, Tab::Assets));
                        }
                        self.resident_panel(ui, Tab::Log);
                    });
            }
            tool_edges = self.work_windows(ctx);
            let (left, right) = tool_edges;
            if !right && self.windows.home(Tab::Inspector) {
                egui::SidePanel::right("xgc-inspector")
                    .frame(frame(PANEL, 9., 6.))
                    .default_width((width * 0.255).clamp(330., 412.))
                    .width_range(294.0..=(width * 0.38).max(310.))
                    .show(ctx, |ui| {
                        ui.set_min_width(ui.available_width());
                        self.resident_panel(ui, Tab::Inspector);
                    });
            }
            if !show_log && show_browser {
                let min = self.browser.minimum_height();
                egui::TopBottomPanel::bottom("content")
                    .frame(frame(PANEL, 9., 5.))
                    .resizable(true)
                    .height_range(min..=(ctx.available_rect().height() * 0.55).max(min.max(145.)))
                    .default_height(min.max(145.))
                    .show(ctx, |ui| self.resident_panel(ui, Tab::Assets));
            }
            if !left && self.windows.home(Tab::Hierarchy) {
                egui::SidePanel::left("xgc-hierarchy")
                    .frame(frame(PANEL, 8., 6.))
                    // 1280 档能区分子项名。1440 档留给视口约 785 点，仍能左右分屏。
                    .default_width((width * 0.20).clamp(266., 336.))
                    .width_range(176.0..=(width * 0.28).max(190.))
                    .show(ctx, |ui| self.resident_panel(ui, Tab::Hierarchy));
            }
        }
        self.advance_particles(ctx);
        self.sync_hud();
        egui::CentralPanel::default()
            .frame(Frame::none().fill(BASE))
            .show(ctx, |ui| {
                if self.windows.maximized() {
                    self.view_layout(ui);
                    canvas(self, ui);
                    self.maximized_tool(ui);
                    return;
                }
                ui.spacing_mut().item_spacing.y = 0.;
                let viewport = ui.available_rect_before_wrap();
                // Scene 画布也接收拖动。给分隔线留出命中区，避免整像素边界被后绘制的画布抢走。
                let mut clip = ui.clip_rect();
                let grip = ui.style().interaction.resize_grab_radius_side;
                if tool_edges.0 {
                    clip.min.x = viewport.left() + grip;
                }
                if tool_edges.1 {
                    clip.max.x = viewport.right() - grip;
                }
                ui.set_clip_rect(clip);
                let scene = self.view_layout(ui);
                let mut view = ui.new_child(egui::UiBuilder::new().max_rect(scene));
                if self.game.scene_visible {
                    frame(PANEL, 6., 4.).show(&mut view, |ui| self.viewport_bar(ui));
                }
                canvas(self, &mut view);
                self.view_targets(ctx, viewport);
            });
        self.panel_targets(ctx, panel_bounds);
        self.resize_hint(ctx);
        feedback.draw(self);
        self.floating_precise(ctx);
        self.finish_picker_frame();
        self.source_audition.end_frame(
            &self.state,
            self.prompt.is_some() || self.windows.visible(Tab::Resources),
        );
        self.finish_reference_click(ctx);
        self.scene_prompt(ctx);
        self.sync_mixer(was_game && !self.game.active);
    }

    // 宽屏从右向左分配工具，剩余区域仍使用主工作区唯一的双视图和游戏时钟。
    fn column_workspace(&mut self, ctx: &egui::Context) {
        let panel = Frame::none()
            .fill(PANEL)
            .inner_margin(Margin::symmetric(8., 6.));
        let width = ctx.screen_rect().width();
        if self.windows.home(Tab::Inspector) {
            egui::SidePanel::right("columns-inspector")
                .frame(panel)
                .width_range(306.0..=(width * 0.21))
                .default_width(width * 0.18)
                .show(ctx, |ui| {
                    ui.set_min_width(ui.available_width());
                    self.resident_panel(ui, Tab::Inspector);
                });
        }
        if self.windows.home(Tab::Assets)
            && self.content_visible(ctx)
            && self.state.project_root().is_some()
        {
            egui::SidePanel::right("columns-assets")
                .frame(panel)
                .width_range(520.0..=(width * 0.32))
                .default_width(534.)
                .show(ctx, |ui| self.resident_panel(ui, Tab::Assets));
        }
        let hierarchy = self.windows.home(Tab::Hierarchy);
        if !hierarchy && !self.home_log() {
            return;
        }
        egui::SidePanel::right("columns-tree")
            .frame(panel)
            .width_range(368.0..=(ctx.available_rect().width() - 420.).clamp(380., 620.))
            .default_width(width * 0.21)
            .show(ctx, |ui| {
                ui.set_min_width(ui.available_width());
                if !hierarchy {
                    self.resident_panel(ui, Tab::Log);
                    return;
                }
                if self.home_log() {
                    let height = ui.available_height();
                    egui::TopBottomPanel::bottom("columns-log")
                        .frame(
                            Frame::none()
                                .fill(PANEL)
                                .inner_margin(Margin::symmetric(0., 6.)),
                        )
                        .resizable(true)
                        .height_range(164.0..=(height * 0.65).max(170.))
                        .default_height(height * 0.43)
                        .show_inside(ui, |ui| self.resident_panel(ui, Tab::Log));
                }
                self.resident_panel(ui, Tab::Hierarchy);
            });
    }

    fn scenes_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_height(30.);
            icon(ui, Icon::Cube, BLUE);
            ui.label(RichText::new("XGC").strong().size(16.));
            ui.separator();
            ui.add_enabled_ui(!self.state.is_playing(), |ui| {
                if tool(ui, Icon::Folder, "Project", GOLD, false)
                    .on_hover_text("Create, open or locate a project")
                    .on_disabled_hover_text("Stop Play to open a project")
                    .clicked()
                {
                    self.request_projects();
                }
                if self.state.current_scene().is_some()
                    && tool(ui, Icon::Layers, "Scenes", BLUE, false)
                        .on_hover_text("Manage scenes, startup and build order")
                        .on_disabled_hover_text("Stop Play to manage scenes")
                        .clicked()
                {
                    self.request_scene_manager();
                }
                if tool(ui, Icon::Details, "Preferences", INK, false)
                    .on_hover_text("Editor preferences")
                    .on_disabled_hover_text("Stop Play to edit preferences")
                    .clicked()
                {
                    self.open_tab(super::windows::Tab::Preferences);
                }
            });
            ui.separator();
            let room = ui.available_width();
            let mut open = None;
            // 切关只替换运行副本。标签跟随层级，保存目标仍由编辑场景决定。
            let current = self.state.diagnostic_scene();
            let playing=self.state.is_playing();
            if self.state.scenes().len() == 0 {
                let name = self
                    .state
                    .path()
                    .and_then(|p| p.file_stem())
                    .and_then(|s| s.to_str())
                    .unwrap_or("Untitled");
                ui.add(egui::Label::new(name).truncate());
            } else {
                let info = (room * 0.55).clamp(498., 710.);
                ui.allocate_ui(vec2((room - info).max(90.), 30.), |ui| {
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
                                    let active = current == path;
                                    let tab = tool(
                                        ui,
                                        Icon::Layers,
                                        name,
                                        if active { GOLD } else { MUTED },
                                        active,
                                    )
                                    .on_hover_text(if playing {
                                        format!("{path}\nUse Window > Scene Loading to test a scene during Play.")
                                    } else { path.to_owned() });
                                    if tab.clicked() && !active {
                                        if playing {
                                            self.status=Some("Use Window > Scene Loading during Play".into());
                                        } else {
                                            open = Some(path.to_owned());
                                        }
                                    }
                                }
                            });
                        });
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.project_bar(ui)
            });
            if let Some(path) = open {
                self.request_scene(path);
            }
        });
    }

    fn footer(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if self.state.project_root().is_some() {
                let browser = tool(
                    ui,
                    Icon::Folder,
                    "Content Browser",
                    GOLD,
                    self.content_visible(ui.ctx()),
                )
                .on_hover_text("Toggle Content Browser   Ctrl+Space");
                let browser = self.windows.panel_handle(browser, Tab::Assets);
                let shortcut = ui.add(egui::Button::new(RichText::new("Ctrl+Space").color(MUTED)));
                if browser.clicked() || shortcut.clicked() {
                    self.toggle_content(ui.ctx());
                }
                self.browser_count(ui);
                ui.separator();
            }
            self.diagnostics_button(ui);
            self.back_to_references(ui);
            let (mode, color) = if self.state.is_paused() {
                ("PAUSED", GOLD)
            } else if self.state.is_playing() {
                ("PLAY", GREEN)
            } else {
                ("EDIT", BLUE)
            };
            ui.colored_label(color, mode);
            ui.separator();
            // 保存场景不提交工程设置。收起工作区后仍给每份草稿一个可点击的返回入口。
            let order = self.windows.pending_order();
            let settings = self.windows.pending_settings();
            let name = self.pending_name();
            if let Some((label, _)) = self.windows.pending_resource() {
                if ui.button(RichText::new(label).color(GOLD)).clicked() {
                    self.open_tab(Tab::Resources);
                }
            }
            if let Some(label) = self.windows.animation_draft() {
                if ui.button(RichText::new(label).color(GOLD)).clicked() {
                    self.open_tab(Tab::Animation);
                }
            }
            if self.windows.particle_draft.is_some()
                && ui
                    .button(RichText::new("Particle draft").color(GOLD))
                    .clicked()
            {
                self.open_tab(Tab::Curves);
            }
            if self.windows.light_draft()
                && ui
                    .button(RichText::new("Light draft").color(GOLD))
                    .clicked()
            {
                self.open_tab(Tab::Lighting);
            }
            if self.windows.graph_draft()
                && ui
                    .button(RichText::new("Graph draft").color(GOLD))
                    .clicked()
            {
                self.open_tab(Tab::Animator);
            }
            if name && ui.button(RichText::new("Name draft").color(GOLD)).clicked() {
                self.show_name();
            }
            #[cfg(windows)]
            if self.windows.pending_build()
                && ui
                    .button(RichText::new("Build draft").color(GOLD))
                    .clicked()
            {
                self.open_tab(super::windows::Tab::Build);
            }
            if order
                && ui
                    .button(RichText::new("Scene List draft").color(GOLD))
                    .clicked()
            {
                self.open_tab(super::windows::Tab::Scenes);
            }
            if settings
                && ui
                    .button(RichText::new("Settings draft").color(GOLD))
                    .clicked()
            {
                self.open_tab(super::windows::Tab::Project);
            }
            let path = self.state.path().map(|p| p.to_string_lossy());
            let text = self
                .status
                .as_deref()
                .or(self.state.current_scene())
                .or(path.as_deref())
                .unwrap_or("Untitled");
            let text = text.lines().next().unwrap_or_default();
            let room = (ui.available_width() - 200.).max(50.);
            ui.allocate_ui(vec2(room, 24.), |ui| {
                ui.add(egui::Label::new(RichText::new(text).color(MUTED)).truncate())
                    .on_hover_text(self.status.as_deref().unwrap_or(text));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.state.is_dirty() {
                    ui.colored_label(GOLD, "Unsaved");
                } else {
                    ui.colored_label(
                        MUTED,
                        if order || settings || name {
                            "Scene clean"
                        } else {
                            "No changes"
                        },
                    );
                }
                ui.separator();
                ui.colored_label(MUTED, format!("{} objects", self.state.world().len()));
            });
        });
    }

    fn viewport_bar(&mut self, ui: &mut Ui) {
        if self.hud.is_some() {
            self.hud_toolbar(ui);
            return;
        }
        let width = ui.available_width();
        let split = self.game.image.is_some();
        let history = self.orbit.has_previous();
        let isolated = self.tree.isolating();
        // 分屏时两侧都要有拖动标题，窄栏将变换按钮收入 Tools。
        let room = width - if isolated { 30. } else { 0. } - if split { 88. } else { 0. };
        let budget = room - if history { 48. } else { 0. };
        let labels = budget >= 670.;
        let small = room < 400.;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.set_height(28.);
            if split {
                let scene = ui.selectable_label(!self.game.active, "Scene");
                if super::game::view_handle(scene, false)
                    .on_hover_text("Maximize Scene   F11   •   Drag to rearrange views")
                    .clicked()
                {
                    self.game.active = false;
                    self.immersive = true;
                }
                if tool(ui, Icon::Close, "", MUTED, false)
                    .on_hover_text("Close Scene")
                    .clicked()
                {
                    self.game.close_scene();
                }
                ui.separator();
            }
            if !small {
                let projection = if room >= 480. || self.state.is_playing() {
                    self.orbit.projection()
                } else {
                    ""
                };
                if tool(ui, Icon::Camera, projection, MUTED, false)
                    .on_hover_text("Switch between perspective and orthographic projection")
                    .clicked()
                {
                    self.orbit.toggle_projection();
                }
                ui.separator();
            }
            if !self.state.is_playing() {
                let transforms = |ui: &mut Ui| {
                    let [move_key, rotate, scale, _] = self.tools.keys;
                    for (mode, symbol, label, key) in [
                        (GizmoMode::Translate, Icon::Move, "Move", move_key),
                        (GizmoMode::Rotate, Icon::Rotate, "Rotate", rotate),
                        (GizmoMode::Scale, Icon::Scale, "Scale", scale),
                    ] {
                        if tool(
                            ui,
                            symbol,
                            if labels { label } else { "" },
                            INK,
                            self.gizmo_mode == mode,
                        )
                        .on_hover_text(format!("{label}   {key}"))
                        .clicked()
                        {
                            self.gizmo_mode = mode;
                        }
                    }
                    ui.separator();
                    if budget >= 515. {
                        self.coordinates.controls(ui, self.gizmo_mode);
                    } else {
                        ui.menu_button("Axes", |ui| self.coordinates.controls(ui, self.gizmo_mode));
                    }
                    if tool(ui, Icon::Snap, "", INK, self.tools.snap)
                        .on_hover_text("Toggle Snapping")
                        .clicked()
                    {
                        self.tools.snap = !self.tools.snap;
                    }
                    let (step, suffix) = match self.gizmo_mode {
                        _ if self.placement.is_some() => (&mut self.tools.grid, " m"),
                        GizmoMode::Translate => (&mut self.tools.grid, " m"),
                        GizmoMode::Rotate => (&mut self.tools.angle_step, "°"),
                        GizmoMode::Scale => (&mut self.tools.scale_step, "×"),
                    };
                    ui.add_enabled(
                        self.tools.snap,
                        egui::DragValue::new(step)
                            .range(super::personal::Tools::STEP)
                            .speed(0.05)
                            .suffix(suffix),
                    )
                    .on_hover_text("Set the snap increment for the current tool");
                };
                if room < 350. {
                    ui.menu_button("Tools", transforms);
                } else {
                    ui.horizontal(transforms);
                }
            }
            if history
                && ui.available_width() >= 145.
                && ui
                    .button("Back")
                    .on_hover_text("Previous view   Alt+Left")
                    .clicked()
            {
                self.orbit.revisit(false);
            }
            if let Some(tab) = self
                .orbit
                .view_menu(ui, self.state.world(), self.tools.grid)
            {
                self.open_tab(tab);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Full, "", INK, self.immersive)
                    .on_hover_text(if self.immersive {
                        "Restore   F11"
                    } else {
                        "Maximize Viewport   F11"
                    })
                    .clicked()
                {
                    self.game.active = false;
                    self.immersive = !self.immersive;
                }
                if isolated
                    && tool(ui, Icon::Eye, "", GOLD, true)
                        .on_hover_text("Exit Isolation    Shift+H")
                        .clicked()
                {
                    self.toggle_isolation();
                }
                if !self.state.is_playing()
                    && ui
                        .add_enabled_ui(
                            self.state.selected().is_some() || !self.state.group().is_empty(),
                            |ui| tool(ui, Icon::Focus, "", INK, false),
                        )
                        .inner
                        .on_hover_text(format!("Frame Selection   {}", self.tools.keys[3]))
                        .clicked()
                {
                    self.focus_selection();
                }
                if ui.available_width() >= tool_width(ui, "") {
                    let label = if ui.available_width() >= tool_width(ui, "Collision") {
                        "Collision"
                    } else {
                        ""
                    };
                    let has_body = self
                        .collider_selection()
                        .any(|id| self.can_inspect_collider(id));
                    let enabled = (!self.state.is_playing() || self.state.is_paused())
                        && (self.show_collision || has_body);
                    let tint = if enabled { INK } else { MUTED };
                    if ui
                        .add_enabled_ui(enabled, |ui| {
                            tool(ui, Icon::Cube, label, tint, self.show_collision && enabled)
                        })
                        .inner
                        .on_hover_text(if self.state.is_paused() {
                            "Show actual colliders and contact pairs in the paused step"
                        } else {
                            "Show selected colliders. Green for solids, yellow for triggers."
                        })
                        .on_disabled_hover_text(
                            if self.state.is_playing() && !self.state.is_paused() {
                                "Pause to inspect collisions"
                            } else {
                                "Select a rigid body, character or slope"
                            },
                        )
                        .clicked()
                    {
                        self.show_collision = !self.show_collision;
                    }
                }
            });
        });
    }
}
