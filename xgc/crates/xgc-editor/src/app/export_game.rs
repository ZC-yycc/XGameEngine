//! 构建窗口预览和导出使用同一配置。体检和启动复验运行在工作线程上。
use super::{
    project::path_label, scene_prompt::line_input, theme, theme::*, windows::Tab, EditorApp,
};
use eframe::egui::{self, Ui};
use progress::Job;
use task::{Action, Outcome};
use xgc_base::scene_catalog::SceneCatalog;
use xgc_host::build::WindowsBuild;
use xgc_store::project::{ProfileDocument, WindowsProfile};

mod locate;
mod profile;
mod progress;
mod task;

#[derive(Clone, Copy)]
enum Details {
    Order,
    Dependencies,
}

#[derive(Default)]
pub(super) struct Export {
    details: Option<Details>,
    document: Option<ProfileDocument>,
    draft: Option<WindowsProfile>,
    defaults: Option<(String, SceneCatalog)>,
    preview: Option<Result<WindowsBuild, String>>,
    path: String,
    job: Option<Job>,
    result: Option<Outcome>,
    message: Option<String>,
}

impl Export {
    pub(super) fn running(&self) -> bool {
        self.job.is_some()
    }
    pub(super) fn dirty(&self) -> bool {
        self.draft
            .as_ref()
            .zip(self.document.as_ref())
            .is_some_and(|(d, base)| d != base.profile())
    }

    fn overview(&mut self, ui: &mut Ui, manifest: &xgc_store::ProjectManifest) {
        let catalog = &manifest.scene_catalog;
        if let Some(details) = self.details {
            if ui.button("Back to profile").clicked() {
                self.details = None;
            }
            match details {
                Details::Order => {
                    ui.strong("Build order");
                    if catalog.build_order.is_empty() {
                        ui.label("No scenes in build order");
                    }
                    for (i, scene) in catalog.build_order.iter().enumerate() {
                        ui.label(format!("{i}    {scene}"));
                    }
                }
                Details::Dependencies => {
                    ui.strong(format!("Registered scenes  {}", catalog.files.len()));
                    for file in &catalog.files {
                        ui.label(&file.world).on_hover_text(&file.scene);
                    }
                    if let Some(input) = &manifest.input {
                        ui.strong("Input map");
                        ui.label(input);
                    }
                    ui.strong(format!("Native plugins  {}", manifest.native_plugins.len()));
                    for plugin in &manifest.native_plugins {
                        ui.label(&plugin.library);
                        ui.label(&plugin.metadata);
                    }
                    ui.separator();
                    ui.colored_label(MUTED, "Run Check Project to inspect asset references.");
                }
            }
            return;
        }
        let Some(document) = &self.document else {
            ui.colored_label(GOLD, profile::INVALID);
            return;
        };
        let Some(preview) = &self.preview else { return };
        let plan = match preview {
            Ok(plan) => plan,
            Err(error) => {
                ui.colored_label(GOLD, error);
                return;
            }
        };
        let current = document.profile();
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MUTED, "Windows x64");
            ui.separator();
            ui.add(egui::Label::new(&plan.executable).truncate())
                .on_hover_text(&plan.executable);
            ui.label(&plan.app.version);
            ui.separator();
            ui.label(profile::quality(current.quality));
            ui.colored_label(
                MUTED,
                if current.diagnostics {
                    "Diagnostics on"
                } else {
                    "Diagnostics off"
                },
            );
        });
        ui.horizontal(|ui| {
            if ui
                .button(format!("Build order  {}", catalog.build_order.len()))
                .clicked()
            {
                self.details = Some(Details::Order);
            }
            ui.colored_label(
                MUTED,
                if current.scene.is_some() {
                    "Startup override"
                } else {
                    "Startup"
                },
            );
            ui.add(egui::Label::new(&plan.startup).truncate())
                .on_hover_text(&plan.startup);
        });
        ui.horizontal(|ui| {
            if ui.button("Dependencies").clicked() {
                self.details = Some(Details::Dependencies);
            }
            ui.colored_label(MUTED, "Icon");
            let icon = current.icon.as_deref().unwrap_or("Template icon");
            ui.add(egui::Label::new(icon).truncate())
                .on_hover_text(icon);
        });
        ui.horizontal(|ui| {
            let default = plan.directory.to_string_lossy();
            let (label, path) = if self.path.trim().is_empty() {
                ("Output", default.as_ref())
            } else {
                ("Override", self.path.trim())
            };
            ui.colored_label(MUTED, label);
            ui.add(egui::Label::new(path).truncate())
                .on_hover_text(path);
        });
        ui.add_enabled_ui(!self.running(), |ui| {
            line_input(
                ui,
                &mut self.path,
                "Override for this export only (absolute folder)",
                false,
            );
        });
    }
}

impl EditorApp<'_> {
    pub(super) fn request_export(&mut self) {
        if self.windows.export.is_none() {
            let Some(session) = self.state.project.as_ref() else {
                return;
            };
            let mut panel = Export::default();
            panel.load(session);
            self.windows.export = Some(panel);
        }
        self.open_tab(Tab::Build);
    }

    pub(super) fn show_export(&mut self, ui: &mut Ui) {
        let Some(mut panel) = self.windows.export.take() else {
            return;
        };
        let Some(session) = &self.state.project else {
            return;
        };
        let m = session.manifest();
        if !panel
            .defaults
            .as_ref()
            .is_some_and(|(name, scenes)| name == &m.name && scenes == &m.scene_catalog)
        {
            panel.refresh(session);
        }
        let busy = panel.running();
        let pending = self.windows.pending_change().map(|(_, s)| s).or_else(|| {
            if self.pending_name() {
                Some("Apply or cancel the name draft first")
            } else if self.state.is_playing() {
                Some("Stop Play first")
            } else if self.state.is_dirty() {
                Some("Save the current scene first")
            } else {
                None
            }
        });
        let mut close = false;
        let mut scenes = false;
        ui.horizontal(|ui| {
            icon(ui, Icon::Cube, BLUE);
            ui.strong("Export Windows Game")
                .on_hover_text("Unsigned 64-bit build. Export tests the player before publishing.");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                scenes = ui.button("Open Scene List").clicked();
            });
        });
        if panel.draft.is_some() {
            panel.edit(ui, session, !self.state.is_playing() && !busy);
        } else {
            if let Some(loc) = &self.location {
                path_label(ui, &loc.path, self.recent.roots(), None, INK).on_hover_text(&loc.path);
            }
            let mut action = None;
            ui.horizontal_wrapped(|ui| {
                let ready = !busy && pending.is_none() && panel.document.is_some();
                if ui
                    .add_enabled(
                        ready && matches!(panel.preview, Some(Ok(_))),
                        egui::Button::new("Export"),
                    )
                    .clicked()
                {
                    action = Some(Action::Build);
                }
                if ui
                    .add_enabled(ready, egui::Button::new("Check Project"))
                    .clicked()
                {
                    action = Some(Action::Check);
                }
                if ui
                    .add_enabled(
                        !busy && !self.state.is_playing() && panel.document.is_some(),
                        egui::Button::new("Edit Profile"),
                    )
                    .clicked()
                {
                    panel.draft = panel.document.as_ref().map(|doc| doc.profile().clone());
                    panel.message = None;
                    panel.result = None;
                }
                if ui.add_enabled(!busy, egui::Button::new("Reload")).clicked() {
                    panel.load(session);
                }
                close = ui.add_enabled(!busy, egui::Button::new("Cancel")).clicked();
            });
            if let Some(action) = action {
                panel.message = None;
                panel.result = None;
                if let Err(e) = self.start_build_task(&mut panel, action) {
                    panel.message = Some(e);
                }
                ui.ctx().request_repaint();
            }
            if let Some(message) = pending {
                ui.colored_label(GOLD, message);
            }
            if let Some(message) = &panel.message {
                ui.colored_label(GOLD, message);
            }
            if let Some(job) = &mut panel.job {
                job.show(ui);
            } else if let Some(result) = &mut panel.result {
                let (back, site) = result.show(ui);
                if let Some(site) = site {
                    self.locate_checked(site);
                }
                if back {
                    panel.result = None;
                }
            } else {
                egui::ScrollArea::vertical()
                    .id_salt(("build-overview", panel.details.is_some()))
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(880.));
                        panel.overview(ui, m);
                    });
            }
        }
        if close {
            self.windows.close(Tab::Build);
        } else {
            self.windows.export = Some(panel);
            if scenes {
                self.request_scene_manager();
            }
        }
    }
}
