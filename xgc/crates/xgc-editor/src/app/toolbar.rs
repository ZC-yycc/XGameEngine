//! 顶部工具栏：Play、场景编辑和预制体操作。

use eframe::egui;

use super::{theme::*, EditorApp, GizmoMode};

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

impl EditorApp<'_> {
    fn action(&mut self, action: Action) {
        if self.state.is_playing() || self.prompt.is_some() {
            return;
        }
        if matches!(action, Action::Save) && self.state.path().is_none() {
            self.request_first_save();
            return;
        }
        self.status = Some(
            match action {
                Action::Save => self.state.save().map(|_| "已保存".to_owned()),
                Action::Undo => self.state.undo().map(|ok| {
                    if ok {
                        "已撤销"
                    } else {
                        "没有可撤销操作"
                    }
                    .to_owned()
                }),
                Action::Redo => self.state.redo().map(|ok| {
                    if ok {
                        "已重做"
                    } else {
                        "没有可重做操作"
                    }
                    .to_owned()
                }),
                Action::Create => self.state.spawn_entity("entity").map(|id| {
                    self.reveal_object(id);
                    format!("已新建实体 {}", id.raw())
                }),
                Action::Delete => self.state.delete_selected().map(|_| "已删除".to_owned()),
            }
            .unwrap_or_else(|e| e),
        );
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.prompt.is_some()
            || ctx.wants_keyboard_input()
            || ctx.memory(|m| m.any_popup_open())
            || self.tree.menu_open
            || self.gizmo.is_some()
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
        if m.command && !m.alt {
            if m.shift && pressed(Key::N) {
                self.new_object();
            }
            if !m.shift && !self.state.is_playing() {
                // 原生后端可能把按键转换成剪贴板事件。只使用场景内的快照，不解析系统文本。
                if pressed(Key::C)
                    || ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)))
                {
                    if let Some(id) = self.state.selected() {
                        self.copy_object(id);
                    }
                } else if pressed(Key::V)
                    || ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))))
                {
                    self.paste_object();
                }
            }
            if pressed(Key::Space) && self.state.project_root().is_some() {
                self.content_open = Some(!self.content_visible(ctx));
                self.diagnostics.open = false;
                self.immersive = false;
            }
            if pressed(Key::S) && !m.shift {
                self.action(Action::Save);
            }
            if pressed(Key::Z) {
                self.action(if m.shift { Action::Redo } else { Action::Undo });
            }
            if pressed(Key::Y) {
                self.action(Action::Redo);
            }
        } else if m.is_none() {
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
            if pressed(Key::Escape) && self.hud.take().is_some() {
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
            if self.hud.is_some() && !pressed(Key::Delete) {
                return;
            }
            if pressed(Key::W) {
                self.gizmo_mode = GizmoMode::Translate;
            }
            if pressed(Key::E) {
                self.gizmo_mode = GizmoMode::Rotate;
            }
            if pressed(Key::R) {
                self.gizmo_mode = GizmoMode::Scale;
            }
            if pressed(Key::F) {
                self.focus_selection();
            }
            if pressed(Key::Home) {
                self.orbit = super::navigation::Orbit::from_world(self.state.world());
            }
            if pressed(Key::Escape) {
                self.state.select(None);
            }
            if pressed(Key::Delete) && self.state.selected().is_some() {
                self.action(Action::Delete);
            }
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui) {
        self.shortcuts(ui.ctx());
        let editable = !self.state.is_playing();
        let wide = ui.available_width() > 1100.;
        ui.horizontal(|ui| {
            ui.set_height(35.);
            ui.spacing_mut().item_spacing.x = 3.;
            ui.add_enabled_ui(editable, |ui| {
                for (action, symbol, label, hint, enabled) in [
                    (
                        Action::Save,
                        Icon::Save,
                        "Save",
                        "保存当前场景   Ctrl+S",
                        true,
                    ),
                    (
                        Action::Undo,
                        Icon::Undo,
                        "Undo",
                        "撤销   Ctrl+Z",
                        self.state.can_undo(),
                    ),
                    (
                        Action::Redo,
                        Icon::Redo,
                        "Redo",
                        "重做   Ctrl+Y",
                        self.state.can_redo(),
                    ),
                    (Action::Create, Icon::New, "Entity", "新建实体", true),
                    (
                        Action::Delete,
                        Icon::Delete,
                        "Delete",
                        "删除所选实体   Delete",
                        self.state.selected().is_some(),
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
                            .clicked()
                        })
                        .inner
                    {
                        self.action(action);
                    }
                }
            });
            ui.separator();
            self.play_controls(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(editable, |ui| {
                    if tool(ui, Icon::Layers, "Prefabs", BLUE, self.prefab_open)
                        .on_hover_text("显示预制体路径与摆放位置")
                        .clicked()
                    {
                        self.prefab_open = !self.prefab_open;
                    }
                    if self.state.can_revert_prefab() && ui.button("Revert").clicked() {
                        self.status = Some(
                            self.state
                                .revert_selected_prefab()
                                .map(|n| format!("已还原 {n} 个实体"))
                                .unwrap_or_else(|e| e),
                        );
                    }
                    if self.state.can_apply_prefab()
                        && ui
                            .button("Apply")
                            .on_hover_text("预览来源资产和受影响的场景，确认后写回")
                            .clicked()
                    {
                        self.request_apply();
                    }
                });
            });
        });
        if self.prefab_open {
            ui.add_enabled_ui(editable, |ui| {
                ui.horizontal(|ui| self.prefab_controls(ui));
            });
        }
    }

    fn play_controls(&mut self, ui: &mut egui::Ui) {
        if ui
            .add_enabled_ui(!self.state.is_playing(), |ui| {
                tool(ui, Icon::Play, "Play", GREEN, false)
            })
            .inner
            .clicked()
        {
            self.next_script_scan = None;
            self.diagnostics.reset_filter();
            self.status = Some(match self.state.play(self.play_trust) {
                Ok(()) => "Play".to_string(),
                Err(err) => err,
            });
            self.poll_play_scripts(ui.ctx(), std::time::Instant::now());
        }
        if self.state.is_paused() {
            if tool(ui, Icon::Play, "Resume", GREEN, false).clicked() {
                self.state.resume();
                self.status = Some("Play".to_string());
            }
        } else if ui
            .add_enabled_ui(self.state.is_playing(), |ui| {
                tool(ui, Icon::Pause, "Pause", GOLD, false)
            })
            .inner
            .clicked()
        {
            self.state.pause();
            self.status = Some("已暂停".to_string());
        }
        if ui
            .add_enabled_ui(self.state.is_paused(), |ui| {
                tool(ui, Icon::Step, "Step", INK, false)
            })
            .inner
            .clicked()
        {
            self.status = match self.state.step() {
                Ok(Some(record)) => Some(format!(
                    "frame={} hash={:016x}",
                    record.frame, record.state_hash
                )),
                Ok(None) => None,
                Err(err) => Some(err),
            };
        }
        if ui
            .add_enabled_ui(self.state.is_playing(), |ui| {
                tool(ui, Icon::Stop, "Stop", AXES[0], false)
            })
            .inner
            .clicked()
        {
            self.state.stop();
            self.status = Some("已停止".to_string());
        }
        if let Some(play) = &mut self.state.play {
            if tool(ui, Icon::Details, "游戏设置", INK, play.settings.is_open())
                .on_hover_text("仅保存到当前工程的 Play 预览目录")
                .clicked()
            {
                play.settings.open(&mut play.runner);
                self.play_audio.clear();
            }
        }
    }

    fn prefab_controls(&mut self, ui: &mut egui::Ui) {
        ui.add(
            egui::TextEdit::singleline(&mut self.prefab_path)
                .desired_width(240.0)
                .hint_text("预制体路径"),
        );
        for (i, value) in self.prefab_position.iter_mut().enumerate() {
            ui.colored_label(AXES[i], ["X", "Y", "Z"][i]);
            ui.add(egui::DragValue::new(value).speed(0.1));
        }
        if ui
            .add_enabled(!self.prefab_path.is_empty(), egui::Button::new("Prefab"))
            .clicked()
        {
            self.status = Some(
                match self.state.instantiate_prefab_file(
                    std::path::Path::new(&self.prefab_path),
                    Some(self.prefab_position),
                ) {
                    Ok(id) => format!("已实例化 {}", id.raw()),
                    Err(err) => err,
                },
            );
        }
    }
}
