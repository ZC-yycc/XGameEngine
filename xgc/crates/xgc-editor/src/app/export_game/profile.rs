//! 配置草稿只保存工程可指定的字段。一次性绝对输出和启动者授权不能写入配置。
use super::{theme::*, Export};
use eframe::egui::{self, Ui};
use xgc_base::render_settings::QualityPreset;
use xgc_host::build::WindowsBuild;
use xgc_store::ProjectSession;

pub(super) const INVALID: &str = "Cannot read export.windows.json. Fix it and reload.";

impl Export {
    pub(super) fn load(&mut self, session: &ProjectSession) {
        self.details = None;
        self.document = session.windows_profile().ok();
        self.draft = None;
        self.result = None;
        self.message = None;
        self.refresh(session);
    }

    pub(super) fn refresh(&mut self, session: &ProjectSession) {
        let m = session.manifest();
        self.defaults = Some((m.name.clone(), m.scene_catalog.clone()));
        self.preview = self
            .document
            .as_ref()
            .map(|d| WindowsBuild::resolve(session, d.profile()));
    }

    fn save(&mut self, session: &ProjectSession) -> Result<(), String> {
        let document = self.document.as_ref().ok_or(INVALID)?;
        let draft = self.draft.as_ref().ok_or("Edit a profile first.")?;
        let plan = WindowsBuild::resolve(session, draft)?;
        if !document
            .matches_disk(session)
            .map_err(|_| "Project changed on disk. Reopen it before saving.")?
        {
            return Err("Profile changed on disk. Cancel and reload.".into());
        }
        self.document = Some(session.save_windows_profile(document, draft).map_err(|e| {
            if e.is_project_conflict() {
                "Project changed on disk. Reopen it before saving."
            } else {
                "Could not save the profile. Check the file and retry."
            }
        })?);
        self.details = None;
        self.preview = Some(Ok(plan));
        self.draft = None;
        self.message = None;
        self.result = None;
        Ok(())
    }

    pub(super) fn edit(&mut self, ui: &mut Ui, session: &ProjectSession, editable: bool) {
        let dirty = self.dirty();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(editable && dirty, egui::Button::new("Save Profile"))
                .clicked()
            {
                if let Err(error) = self.save(session) {
                    self.message = Some(error);
                }
            }
            if ui.button("Cancel").clicked() {
                self.draft = None;
                self.message = None;
            }
            ui.colored_label(
                if dirty { GOLD } else { MUTED },
                if dirty {
                    "Unsaved"
                } else {
                    "export.windows.json"
                },
            );
        });
        if let Some(msg) = &self.message {
            ui.colored_label(GOLD, msg);
        }
        let Some(draft) = &mut self.draft else { return };
        let catalog = &session.manifest().scene_catalog;
        egui::ScrollArea::vertical()
            .id_salt("profile-edit")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(760.));
                ui.add_enabled_ui(editable, |ui| {
                    input(ui, "Name", "Application name", &mut draft.name);
                    input(ui, "Version", "1.0.0", &mut draft.version);
                    input(ui, "Output", "Folder name", &mut draft.output);
                    input(ui, "Icon", "Optional PNG", &mut draft.icon);
                    ui.horizontal(|ui| {
                        title(ui, "Startup");
                        egui::ComboBox::from_id_salt("startup")
                            .width((ui.available_width() - 4.).min(430.))
                            .truncate()
                            .selected_text(draft.scene.as_deref().unwrap_or("Project startup"))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut draft.scene, None, "Project startup");
                                for file in &catalog.files {
                                    ui.selectable_value(
                                        &mut draft.scene,
                                        Some(file.scene.clone()),
                                        &file.scene,
                                    );
                                }
                            });
                    });
                    ui.horizontal_wrapped(|ui| {
                        title(ui, "Quality");
                        egui::ComboBox::from_id_salt("quality")
                            .width(148.)
                            .selected_text(quality(draft.quality))
                            .show_ui(ui, |ui| {
                                for value in [
                                    None,
                                    Some(QualityPreset::Low),
                                    Some(QualityPreset::Medium),
                                    Some(QualityPreset::High),
                                ] {
                                    ui.selectable_value(&mut draft.quality, value, quality(value));
                                }
                            });
                        ui.checkbox(&mut draft.diagnostics, "Diagnostics")
                            .on_hover_text(
                                "Show the scene path and frame statistics in the player.",
                            );
                    });
                    ui.colored_label(
                        MUTED,
                        "Blank fields use defaults. Icons must be 256 x 256 RGBA8 PNGs.",
                    );
                });
            });
    }
}

fn title(ui: &mut Ui, name: &str) {
    ui.add_sized(
        [82., 22.],
        egui::Label::new(egui::RichText::new(name).color(MUTED)).halign(egui::Align::Min),
    );
}
fn input(ui: &mut Ui, name: &str, hint: &str, value: &mut Option<String>) {
    let mut text = value.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        title(ui, name);
        if ui
            .add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            *value = (!text.is_empty()).then_some(text);
        }
    });
}

pub(super) fn quality(preset: Option<QualityPreset>) -> &'static str {
    match preset {
        None => "Project quality",
        Some(QualityPreset::Low) => "Low",
        Some(QualityPreset::Medium) => "Medium",
        Some(QualityPreset::High) => "High",
    }
}
