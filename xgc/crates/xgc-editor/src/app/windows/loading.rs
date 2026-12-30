//! 只操纵 Play 副本。切换页签、关闭工具、重排布局均不改变宿主任务。
use super::{egui, EditorApp, Ui, BLUE, GOLD, GREEN, MUTED};
use xgc_host::{LoadPhase, SceneLoad};
mod cache;
pub(super) use cache::View;

impl EditorApp<'_> {
    pub(super) fn loading_panel(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let open = &mut self.windows.models.open;
            ui.selectable_value(open, false, "Scene Requests");
            ui.selectable_value(open, true, "Model Cache");
        });
        ui.separator();
        if self.windows.models.open {
            self.models_panel(ui);
            return;
        }
        let paused = self.state.is_paused();
        let Some(session) = &mut self.state.play else {
            ui.strong("Scene Loading");
            ui.label("Start Play to prepare a registered scene and inspect load requests.");
            return;
        };
        let runner = &mut session.runner;
        let Some(catalog) = runner.scene_catalog() else {
            ui.label("Open a project with registered scenes to test scene changes.");
            return;
        };
        let current = runner
            .current_scene()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let active = catalog.find_scene(&current).ok().flatten();
        let mut prepare = None;
        let mut activate = None;
        let mut cancel = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(GREEN, "Live scene");
                    ui.strong(&current);
                    ui.colored_label(
                        MUTED,
                        format!(
                            "Generation {}    Objects    {}",
                            runner.scene_generation(),
                            runner.world().len()
                        ),
                    );
                });
                let mut requests = runner.scene_loads();
                let last = requests.next();
                let pending = last.is_some_and(|r| {
                    matches!(
                        r.phase,
                        LoadPhase::Requested
                            | LoadPhase::Preparing
                            | LoadPhase::Ready
                            | LoadPhase::Activating
                    )
                });
                if let Some(r) = last {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        title(ui, r);
                        if r.phase == LoadPhase::Ready
                            && ui
                                .button("Activate")
                                .on_hover_text("Replace the Play world on the next fixed step")
                                .clicked()
                        {
                            activate = Some(r.ticket);
                        }
                        if pending && ui.button("Cancel Load").clicked() {
                            cancel = Some(r.ticket);
                        }
                        if r.phase == LoadPhase::Failed && ui.button("Retry Load").clicked() {
                            prepare = Some(r.scene.clone());
                        }
                    });
                    if let Some(error) = r.error {
                        ui.colored_label(GOLD, format!("{error}. The live scene was kept."));
                    }
                    if r.phase != LoadPhase::Requested {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("Assets checked    {} / {}", r.checked, r.total));
                            ui.colored_label(
                                MUTED,
                                format!(
                                    "Objects    {}    Model cache at check    {:.1} KiB",
                                    r.entities,
                                    r.model_bytes as f64 / 1024.
                                ),
                            );
                        });
                        if r.total > 0 {
                            ui.add(
                                egui::ProgressBar::new(r.checked as f32 / r.total as f32)
                                    .desired_width(ui.available_width().min(490.))
                                    .desired_height(5.),
                            );
                        }
                        if let Some(asset) = &r.asset {
                            ui.label(asset);
                        }
                    }
                }
                if paused && pending {
                    ui.colored_label(
                        GOLD,
                        if last.unwrap().phase == LoadPhase::Ready {
                            "Paused. Choose Activate, then Step to switch scenes."
                        } else {
                            "Paused. Use Step or Resume to continue."
                        },
                    );
                }
                ui.separator();
                ui.strong("Registered scenes");
                for file in catalog
                    .files
                    .iter()
                    .filter(|f| Some(*f) != active)
                    .chain(active)
                {
                    ui.push_id(&file.scene, |ui| {
                        ui.horizontal(|ui| {
                            let button = if Some(file) == active {
                                "Prepare Reload"
                            } else {
                                "Prepare"
                            };
                            if ui
                                .add_enabled(!pending, egui::Button::new(button))
                                .on_disabled_hover_text("Finish or cancel the pending load first")
                                .clicked()
                            {
                                prepare = Some(file.scene.clone());
                            }
                            ui.add(egui::Label::new(&file.scene).wrap());
                        })
                    });
                }
                if let Some(first) = requests.next() {
                    ui.separator();
                    ui.strong("Previous requests");
                    for r in std::iter::once(first).chain(requests) {
                        ui.horizontal_wrapped(|ui| title(ui, r));
                        if let Some(error) = r.error {
                            ui.colored_label(
                                GOLD,
                                format!("{error}   {}", r.asset.as_deref().unwrap_or_default()),
                            );
                        }
                    }
                }
            });
        let ok = if let Some(path) = prepare {
            runner.prepare_scene(&path).is_ok()
        } else if let Some(ticket) = activate {
            runner.activate_scene(ticket)
        } else if let Some(ticket) = cancel {
            runner.cancel_scene(ticket)
        } else {
            true
        };
        if !ok {
            self.status = Some("Scene request changed. Check the live scene and try again.".into());
        }
    }
}

fn title(ui: &mut Ui, r: &SceneLoad) {
    ui.colored_label(MUTED, format!("Request {}", r.ticket));
    ui.colored_label(
        match r.phase {
            LoadPhase::Ready | LoadPhase::Active => GREEN,
            LoadPhase::Cancelled => MUTED,
            LoadPhase::Failed => GOLD,
            _ => BLUE,
        },
        format!("{:?}", r.phase),
    );
    ui.label(&r.scene);
}
