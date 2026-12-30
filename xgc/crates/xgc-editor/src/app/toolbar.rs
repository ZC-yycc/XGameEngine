//! 顶部工具栏：Play、场景编辑和预制体操作。

use eframe::egui;

use super::{theme::*, EditorApp, GizmoMode};

mod feedback;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
enum Action {
    Save,
    Undo,
    Redo,
    Create,
    Delete,
}

// egui 0.30 的 menu_button 把菜单画在前景区域，Memory::any_popup_open 只覆盖普通弹出框。
// 工具栏比菜单先绘制，须检查上一帧仍可见的区域，尤其是 Esc 已释放文本焦点的这一帧。
pub(super) fn menu_open(ctx: &egui::Context) -> bool {
    ctx.memory(|m| {
        m.any_popup_open()
            || m.layer_ids()
                .any(|layer| layer.order == egui::Order::Foreground && m.areas().is_visible(&layer))
    })
}

// 起手帧工具栏先于拖动源绘制，放手帧 egui 已经结束拖动。两端都要隔离按键。
pub(super) fn dragging(ctx: &egui::Context) -> bool {
    ctx.dragged_id().is_some()
        || ctx.drag_stopped_id().is_some()
        || egui::DragAndDrop::has_any_payload(ctx)
}

impl EditorApp<'_> {
    fn action(&mut self, action: Action) {
        if self.state.is_playing() || self.prompt.is_some() {
            return;
        }
        // 撤销新建或重做删除会让草稿的行消失。输入框自己的撤销仍由 egui 处理。
        if !matches!(action, Action::Create) && !self.name_ready() {
            return;
        }
        if matches!(action, Action::Save) && self.state.path().is_none() {
            self.request_first_save();
            return;
        }
        self.status = Some(
            match action {
                Action::Save => match self.state.save() {
                    Ok(()) => Ok("Saved".to_owned()),
                    Err(_) => {
                        self.save_failure();
                        return;
                    }
                },
                Action::Undo => self
                    .state
                    .undo()
                    .map(|ok| if ok { "Undone" } else { "Nothing to undo" }.to_owned()),
                Action::Redo => self
                    .state
                    .redo()
                    .map(|ok| if ok { "Redone" } else { "Nothing to redo" }.to_owned()),
                Action::Create => self.state.spawn_entity("entity").map(|id| {
                    self.reveal_object(id);
                    format!("Created entity {}", id.raw())
                }),
                Action::Delete => self.request_removal(),
            }
            .unwrap_or_else(|e| e),
        );
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if menu_open(ctx) {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.cancel_curve_drag() {
            return;
        }
        if self.placement.is_some() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.placement = None;
            self.status = Some("Placement canceled".into());
            return;
        }
        if self.prompt.is_none() && self.cancel_name_key(ctx) {
            return;
        }
        // Esc 在布局前已释放输入焦点。仍要让属性控件读到它，不能同时清空搜索或选区。
        if self
            .inspector_text
            .take()
            .is_some_and(|id| ctx.memory(|m| m.had_focus_last_frame(id)))
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            return;
        }
        use egui::Key;
        let pressed = |k| {
            ctx.input(|i| {
                i.events.iter().any(
                    |e| matches!(e,egui::Event::Key{key,pressed:true,repeat:false,..} if *key==k),
                )
            })
        };
        let m = ctx.input(|i| i.modifiers);
        if self.hud.as_ref().is_some_and(|canvas| canvas.dragging()) {
            if pressed(Key::Escape) {
                self.cancel_hud_drag();
            }
            return;
        }
        if dragging(ctx) {
            return;
        }
        let game_focus = super::game::Game::keyboard_focus(ctx);
        let blocked = self.prompt.is_some()
            || self.windows.exporting()
            || (!game_focus && ctx.wants_keyboard_input())
            || self.tree.menu_open
            || self.marquee.is_some()
            || self.gizmo.is_some();
        // 游戏画面已取得按键时，仍允许用原快捷键停止试玩。编辑文本、弹窗和拖动期间不抢键。
        if !blocked {
            if game_focus && m.shift && !m.command && !m.alt && pressed(Key::Escape) {
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, Key::Escape));
                self.game.release_focus(ctx);
                return;
            }
            if m.command
                && !(m.shift && m.alt)
                && pressed(Key::P)
                && (self.state.is_playing() || (!m.shift && !m.alt))
                && ctx.input_mut(|i| i.consume_key(m, Key::P))
            {
                if m.shift {
                    self.pause_or_resume();
                } else if m.alt {
                    if self.state.is_paused() {
                        self.single_step();
                    }
                } else {
                    self.toggle_play(ctx);
                }
                return;
            }
        }
        if game_focus {
            if pressed(Key::F11) {
                self.immersive = !self.immersive;
            }
            return;
        }
        if blocked {
            return;
        }
        if m == egui::Modifiers::SHIFT
            && pressed(Key::H)
            && !self.state.is_playing()
            && self.hud.is_none()
        {
            self.toggle_isolation();
            return;
        }
        if m.alt && !m.command && !m.shift && self.hud.is_none() && self.game.scene_visible {
            for (key, forward) in [(Key::ArrowLeft, false), (Key::ArrowRight, true)] {
                if pressed(key) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, key)) {
                    self.orbit.revisit(forward);
                    return;
                }
            }
        }
        if m.command && !m.alt {
            if !m.shift && pressed(Key::Num6) && ctx.input_mut(|i| i.consume_key(m, Key::Num6)) {
                self.open_tab(super::windows::Tab::Animation);
                return;
            }
            if m.shift && pressed(Key::N) {
                self.new_object();
            }
            if !m.shift && !self.state.is_playing() {
                // 原生后端可能把按键转换成剪贴板事件。只使用场景内的快照，不解析系统文本。
                if pressed(Key::C)
                    || ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)))
                {
                    self.copy_object(None);
                } else if pressed(Key::D) {
                    self.duplicate_objects(None);
                } else if pressed(Key::G) {
                    self.group_objects();
                } else if pressed(Key::V)
                    || ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))))
                {
                    self.paste_object();
                }
            }
            if !m.shift && pressed(Key::Space) && self.state.project_root().is_some() {
                self.toggle_content(ctx);
            }
            if pressed(Key::S) && !self.state.is_playing() {
                if m.shift {
                    if self.state.current_scene().is_some() {
                        self.request_project_copy();
                    } else if self.can_leave_project() {
                        self.request_first_save();
                    }
                } else {
                    self.action(Action::Save);
                }
            }
            if pressed(Key::Z) {
                self.action(if m.shift { Action::Redo } else { Action::Undo });
            }
            if pressed(Key::Y) {
                self.action(Action::Redo);
            }
        } else if m.is_none() {
            if pressed(Key::Escape) && self.cancel_removal() {
                return;
            }
            if pressed(Key::F2) {
                if let Some(id) = self.state.selected() {
                    self.begin_name(id);
                }
                return;
            }
            if (pressed(Key::Escape) || pressed(Key::F11)) && self.windows.restore() {
                return;
            }
            if pressed(Key::F11) {
                self.immersive = !self.immersive;
            }
            if pressed(Key::Escape) && self.immersive {
                self.immersive = false;
                return;
            }
            if pressed(Key::Escape) && self.plugin_details.take().is_some() {
                return;
            }
            if pressed(Key::Escape) && self.precise_open() {
                self.close_precise();
                return;
            }
            if pressed(Key::Escape) && self.windows.visible(super::windows::Tab::SaveScene) {
                self.windows.close(super::windows::Tab::SaveScene);
                return;
            }
            if pressed(Key::Escape) && self.windows.visible(super::windows::Tab::Copy) {
                self.leave_copy();
                return;
            }
            if pressed(Key::Escape) && self.windows.visible(super::windows::Tab::Projects) {
                self.windows.close(super::windows::Tab::Projects);
                return;
            }
            if pressed(Key::Escape) && self.windows.visible(super::windows::Tab::PrefabReview) {
                self.windows.close(super::windows::Tab::PrefabReview);
                return;
            }
            if pressed(Key::Escape) && self.windows.visible(super::windows::Tab::Resources) {
                if self.resource_ready() {
                    self.windows.close(super::windows::Tab::Resources);
                }
                return;
            }
            if pressed(Key::Escape) && self.hud.is_some() {
                if !self.hud.as_mut().is_some_and(|c| c.end_test()) {
                    self.hud = None;
                }
                return;
            }
            if pressed(Key::Escape) && self.source_visit.is_some() && self.content_visible(ctx) {
                self.leave_source();
                return;
            }
            if pressed(Key::Escape) && !self.object_query.is_empty() {
                self.cancel_object_search();
                return;
            }
            if self.state.is_playing() {
                return;
            }
            if self
                .hud
                .as_ref()
                .is_some_and(|c| c.testing() || !pressed(Key::Delete))
            {
                return;
            }
            let [move_key, rotate, scale, focus] = self.tools.keys.map(|c| {
                Key::from_name(c.encode_utf8(&mut [0; 4])).expect("Validated scene shortcut")
            });
            if pressed(move_key) {
                self.gizmo_mode = GizmoMode::Translate;
            }
            if pressed(rotate) {
                self.gizmo_mode = GizmoMode::Rotate;
            }
            if pressed(scale) {
                self.gizmo_mode = GizmoMode::Scale;
            }
            if pressed(focus) {
                self.focus_selection();
            }
            if pressed(Key::Home) {
                self.orbit.reset(self.state.world());
            }
            if pressed(Key::Escape) {
                self.state.select(None);
            }
            if pressed(Key::Delete)
                && (self.state.selected().is_some() || !self.state.group().is_empty())
            {
                self.action(Action::Delete);
            }
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui) -> feedback::Feedback {
        let mut feedback = feedback::Feedback::default();
        self.shortcuts(ui.ctx());
        let editable = !self.state.is_playing() && !self.windows.exporting();
        let wide = ui.available_width() > 1100.;
        ui.horizontal(|ui| {
            ui.set_height(35.);
            ui.spacing_mut().item_spacing.x = 3.;
            if self.state.is_playing() {
                feedback.clock(ui, wide);
            } else {
                ui.add_enabled_ui(editable, |ui| {
                    for (action, symbol, label, hint, enabled) in [
                        (
                            Action::Save,
                            Icon::Save,
                            "Save",
                            "Save Scene   Ctrl+S",
                            true,
                        ),
                        (
                            Action::Undo,
                            Icon::Undo,
                            "Undo",
                            "Undo   Ctrl+Z",
                            self.state.can_undo(),
                        ),
                        (
                            Action::Redo,
                            Icon::Redo,
                            "Redo",
                            "Redo   Ctrl+Y",
                            self.state.can_redo(),
                        ),
                        (Action::Create, Icon::New, "Entity", "Create Entity", true),
                        (
                            Action::Delete,
                            Icon::Delete,
                            "Delete",
                            "Delete Selection   Delete",
                            self.state.selected().is_some() || !self.state.group().is_empty(),
                        ),
                    ] {
                        if matches!(action, Action::Create) {
                            ui.separator();
                        }
                        let color = if matches!(action, Action::Create) {
                            GREEN
                        } else {
                            INK
                        };
                        let disabled = if self.windows.exporting() {
                            "Wait for export to finish"
                        } else {
                            match action {
                                Action::Undo => "No edits to undo",
                                Action::Redo => "No edits to redo",
                                Action::Delete => "Select an object first",
                                _ => hint,
                            }
                        };
                        if ui
                            .add_enabled_ui(enabled, |ui| {
                                tool(
                                    ui,
                                    symbol,
                                    if wide || matches!(action, Action::Save) {
                                        label
                                    } else {
                                        ""
                                    },
                                    color,
                                    false,
                                )
                                .on_hover_text(hint)
                                .on_disabled_hover_text(disabled)
                                .clicked()
                            })
                            .inner
                        {
                            self.action(action);
                        }
                    }
                });
            }
            ui.separator();
            ui.add_enabled_ui(!self.windows.exporting(), |ui| self.play_controls(ui));
            if self.immersive {
                ui.separator();
                if tool(ui, Icon::Full, "Restore   F11", INK, true)
                    .on_hover_text("Return to the panel layout")
                    .clicked()
                {
                    self.immersive = false;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.window_menu(ui);
                if self.state.is_playing() {
                    feedback.recent(ui);
                    return;
                }
                ui.add_enabled_ui(editable, |ui| {
                    if tool(ui, Icon::Layers, "Prefabs", BLUE, self.precise_open())
                        .on_hover_text("Preview and place a prefab at exact world coordinates")
                        .clicked()
                    {
                        if self.precise_open() {
                            self.close_precise();
                        } else {
                            self.open_precise(None);
                        }
                    }
                    // 工具栏始终操作层级选择。锁定面板指向别处时把实际选择写在按钮上。
                    let target = self
                        .state
                        .selected()
                        .filter(|id| Some(*id) != self.state.inspected());
                    let label = |verb: &str| {
                        target.map_or_else(|| verb.to_owned(), |id| format!("{verb} #{id}"))
                    };
                    if self.state.can_revert_prefab()
                        && ui
                            .button(label("Revert"))
                            .on_hover_text("Revert the selected prefab instance")
                            .clicked()
                        && self.name_ready()
                    {
                        self.status = Some(
                            self.state
                                .revert_selected_prefab()
                                .map(|n| format!("Reverted {n} entities"))
                                .unwrap_or_else(|e| e),
                        );
                    }
                    if self.state.can_apply_prefab()
                        && ui
                            .button(label("Apply"))
                            .on_hover_text(
                                "Preview the source asset and affected scenes before applying",
                            )
                            .clicked()
                        && self.name_ready()
                    {
                        self.request_apply();
                    }
                });
            });
        });
        feedback
    }

    fn toggle_play(&mut self, ctx: &egui::Context) {
        if self.state.is_playing() {
            self.state.stop();
            self.status = Some("Stopped".to_string());
        } else {
            if !self.name_ready() || !self.particle_ready() || !self.resource_ready() {
                return;
            }
            self.next_script_scan = None;
            self.diagnostics.reset_filter();
            self.status = Some(match self.state.play(self.play_trust) {
                Ok(()) => "Play".to_string(),
                Err(err) => self
                    .state
                    .play_log
                    .entries
                    .back()
                    .filter(|(_, issue)| issue.kind == crate::play_log::Kind::Plugin)
                    .map_or(err, |(_, issue)| {
                        format!(
                            "Play blocked   native_plugins   {}. See Play Log",
                            issue.message
                        )
                    }),
            });
            self.poll_play_scripts(ctx, std::time::Instant::now());
        }
    }

    fn single_step(&mut self) {
        self.status = match self.state.step_at(self.game.size) {
            Ok(Some(record)) => Some(format!(
                "Step {}   State {:016x}",
                self.state.play_log.step, record.state_hash
            )),
            Ok(None) => None,
            Err(err) => Some(self.state.play_log.feedback(err)),
        };
    }

    fn pause_or_resume(&mut self) {
        if self.state.is_paused() {
            self.state.resume();
            self.status = Some("Play".into());
        } else {
            self.state.pause();
            self.status = Some("Paused".into());
        }
    }

    fn play_controls(&mut self, ui: &mut egui::Ui) {
        let reason = |text| {
            if self.windows.exporting() {
                "Wait for export to finish"
            } else {
                text
            }
        };
        let step_hint = reason(if self.state.is_playing() {
            "Pause to step one frame"
        } else {
            "Start Play and pause to step"
        });
        let inactive = reason("Start Play first");
        let playing = reason("Play is already running");
        if ui
            .add_enabled_ui(!self.state.is_playing(), |ui| {
                tool(ui, Icon::Play, "Play", GREEN, false)
                    .on_hover_text("Play   Ctrl+P")
                    .on_disabled_hover_text(playing)
            })
            .inner
            .clicked()
        {
            self.toggle_play(ui.ctx());
        }
        if self.state.is_paused() {
            if tool(ui, Icon::Play, "Resume", GREEN, false)
                .on_hover_text("Resume   Ctrl+Shift+P")
                .clicked()
            {
                self.pause_or_resume();
            }
        } else if ui
            .add_enabled_ui(self.state.is_playing(), |ui| {
                tool(ui, Icon::Pause, "Pause", GOLD, false)
                    .on_hover_text("Pause   Ctrl+Shift+P")
                    .on_disabled_hover_text(inactive)
            })
            .inner
            .clicked()
        {
            self.pause_or_resume();
        }
        if ui
            .add_enabled_ui(self.state.is_paused(), |ui| {
                tool(ui, Icon::Step, "Step", INK, false)
                    .on_hover_text("Advance one fixed step   Ctrl+Alt+P")
                    .on_disabled_hover_text(step_hint)
            })
            .inner
            .clicked()
        {
            self.single_step();
        }
        if ui
            .add_enabled_ui(self.state.is_playing(), |ui| {
                tool(ui, Icon::Stop, "Stop", AXES[0], false)
                    .on_hover_text("Stop   Ctrl+P")
                    .on_disabled_hover_text(inactive)
            })
            .inner
            .clicked()
        {
            self.toggle_play(ui.ctx());
        }
    }
}
