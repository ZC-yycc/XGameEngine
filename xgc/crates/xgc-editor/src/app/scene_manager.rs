//! 发布顺序与入口独立编辑。确认前仅持有目录副本，始终保留当前场景草稿。
use super::{scene_prompt::line_input, theme::*, windows::Tab, EditorApp};
use eframe::egui::{self, RichText, Ui};
use xgc_base::path::normalize_project_relative;
use xgc_store::SceneCatalog;

pub(super) struct SceneManager {
    original: SceneCatalog,
    catalog: SceneCatalog,
    add: String,
    focus: bool,
    error: Option<String>,
}

impl EditorApp<'_> {
    pub(super) fn request_scene_manager(&mut self) {
        let Some(project) = self.state.project.as_ref() else {
            return;
        };
        self.immersive = false;
        if self.windows.scenes.is_some() {
            self.open_tab(Tab::Scenes);
            return;
        }
        let mut catalog = project.manifest().scene_catalog.clone();
        for key in catalog
            .build_order
            .iter_mut()
            .chain(std::iter::once(&mut catalog.entry_scene))
        {
            *key = normalize_project_relative(key).expect("Validated scene registration");
        }
        self.windows.scenes = Some(SceneManager {
            original: catalog.clone(),
            catalog,
            add: String::new(),
            focus: true,
            error: None,
        });
        self.open_tab(Tab::Scenes);
    }

    pub(super) fn show_scene_manager(&mut self, ui: &mut Ui) {
        let editable = !self.state.is_playing() && !self.windows.exporting();
        let Some(manager) = &mut self.windows.scenes else {
            return;
        };
        let mut save = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            ui.strong("Build order");
            if manager.dirty() {
                ui.colored_label(GOLD, "Unsaved");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if manager.add.trim().is_empty() {
                    "Save Settings"
                } else {
                    "Save and Add"
                };
                save = ui
                    .add_enabled_ui(editable, |ui| tool(ui, Icon::Save, label, INK, true))
                    .inner
                    .on_disabled_hover_text("Stop Play or wait for the export to finish")
                    .clicked();
                cancel = ui
                    .button("Cancel")
                    .on_hover_text("Discard Scene List changes")
                    .clicked();
            });
        });
        line_input(
            ui,
            &mut manager.add,
            "New scene name (optional)",
            std::mem::take(&mut manager.focus),
        );
        if let Some(err) = &manager.error {
            ui.add(egui::Label::new(RichText::new(err).color(AXES[0])).truncate())
                .on_hover_text(err);
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("order")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                manager.list(ui);
            });
        if cancel {
            self.windows.close(Tab::Scenes);
            self.status = None;
            return;
        }
        if save && editable {
            let Some(project) = self.state.project.as_mut() else {
                return;
            };
            let add = (!manager.add.trim().is_empty()).then_some(manager.add.as_str());
            let catalog = &manager.catalog;
            match project.edit_scenes(&catalog.entry_scene, &catalog.build_order, add) {
                Ok(()) => {
                    self.status = Some(if let Some(name) = add {
                        format!("Added scene {name}. Select its tab to open it.")
                    } else {
                        "Saved startup scene and build order".into()
                    });
                    self.windows.close(Tab::Scenes);
                }
                Err(err) => manager.error = Some(super::windows::settings_error(&err, true).into()),
            }
        }
    }
}

impl SceneManager {
    pub(super) fn dirty(&self) -> bool {
        !self.add.trim().is_empty() || self.catalog != self.original
    }

    fn list(&mut self, ui: &mut Ui) {
        let mut rows = self.catalog.build_order.clone();
        let listed = rows.len();
        rows.extend(
            self.catalog
                .files
                .iter()
                .filter(|f| !self.catalog.build_order.contains(&f.scene))
                .map(|f| f.scene.clone()),
        );
        for (i, scene) in rows.into_iter().enumerate() {
            ui.push_id(&scene, |ui| {
                ui.horizontal(|ui| {
                    let included = i < listed;
                    let index = if included {
                        i.to_string()
                    } else {
                        "—".into()
                    };
                    ui.add_sized(
                        [30., 24.],
                        egui::Label::new(RichText::new(index).color(MUTED)),
                    );
                    let path = self
                        .catalog
                        .files
                        .iter()
                        .find(|f| f.scene == scene)
                        .expect("Registered scenes");
                    ui.allocate_ui(egui::vec2(ui.available_width() - 280., 25.), |ui| {
                        ui.add(egui::Label::new(RichText::new(&scene).color(INK)).truncate())
                            .on_hover_text(&path.world);
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let order = &mut self.catalog.build_order;
                        if included {
                            if ui
                                .button("Exclude")
                                .on_hover_text("Keep the scene registered and on disk")
                                .clicked()
                            {
                                order.remove(i);
                            }
                            if ui
                                .add_enabled(i + 1 < listed, egui::Button::new("Down"))
                                .clicked()
                            {
                                order.swap(i, i + 1);
                            }
                            if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                                order.swap(i, i - 1);
                            }
                        } else if ui.button("Include").clicked() {
                            order.push(scene.clone());
                        }
                        if self.catalog.entry_scene == scene {
                            ui.colored_label(GREEN, "Startup");
                        } else if ui.button("Set Startup").clicked() {
                            self.catalog.entry_scene = scene.clone();
                        }
                    });
                });
            });
        }
    }
}
