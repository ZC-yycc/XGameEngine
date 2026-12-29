//! 发布顺序与入口独立编辑。确认前仅持有目录副本，始终保留当前场景草稿。
use super::{
    scene_prompt::{line_input, Prompt},
    theme::*,
    EditorApp,
};
use eframe::egui::{self, RichText, Ui};
use xgc_base::path::normalize_project_relative;
use xgc_store::SceneCatalog;

pub(super) struct SceneManager {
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
        let mut catalog = project.manifest().scene_catalog.clone();
        for key in catalog
            .build_order
            .iter_mut()
            .chain(std::iter::once(&mut catalog.entry_scene))
        {
            *key = normalize_project_relative(key).expect("Validated scene registration");
        }
        self.prompt = Some(Prompt::Scenes(Box::new(SceneManager {
            catalog,
            add: String::new(),
            focus: true,
            error: None,
        })));
    }

    pub(super) fn show_scene_manager(
        &mut self,
        ctx: &egui::Context,
        mut manager: Box<SceneManager>,
    ) {
        let mut save = false;
        let mut cancel = false;
        let dialog = egui::Modal::new(egui::Id::new("scene-manager"))
            .backdrop_color(egui::Color32::from_black_alpha(145))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| {
                ui.set_width(686.);
                ui.spacing_mut().item_spacing.y = 8.;
                ui.horizontal(|ui| {
                    icon(ui, Icon::Layers, GOLD);
                    ui.label(RichText::new("Scenes").strong().size(18.).color(INK));
                    ui.add(
                        egui::Label::new(
                            RichText::new(self.state.project_name().unwrap_or_default())
                                .color(MUTED),
                        )
                        .truncate(),
                    );
                });
                ui.label("The project opens the startup scene. Build order starts at 0 and does not change startup.");
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height((ctx.screen_rect().height() - 360.).max(110.))
                    .id_salt("order")
                    .show(ui, |ui| manager.list(ui));
                ui.separator();
                ui.strong("New Scene");
                line_input(
                    ui,
                    &mut manager.add,
                    "Optional scene name, such as Victory",
                    std::mem::take(&mut manager.focus),
                );
                ui.colored_label(
                    MUTED,
                    "New scenes go in scenes/ at the end of the build list. Open the new tab after saving.",
                );
                if let Some(err) = &manager.error {
                    ui.add(egui::Label::new(RichText::new(err).color(AXES[0])).wrap());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if manager.add.trim().is_empty() {
                        "Save Settings"
                    } else {
                        "Save and Add"
                    };
                    save = tool(ui, Icon::Save, label, INK, true).clicked();
                    cancel = tool(ui, Icon::Close, "Cancel", MUTED, false).clicked();
                });
            });
        if cancel || dialog.should_close() {
            return;
        }
        if save && !self.state.is_playing() {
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
                    return;
                }
                Err(err) => manager.error = Some(err.to_string()),
            }
        }
        self.prompt = Some(Prompt::Scenes(manager));
    }
}

impl SceneManager {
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
