//! 工程选项与场景历史分开。编辑时只维护字段副本，保存成功后再让渲染器采用新清单。
use super::{settings::field, EditorApp};
use crate::app::theme::*;
use eframe::egui::{self, Ui};
use xgc_base::render_settings::{QualityPreset, ToneMapMode, MAX_EXPOSURE, MIN_EXPOSURE};
use xgc_store::{project::ProjectSettings, StoreError};

mod controller;
mod options;
pub(super) use controller::ControllerMonitor;

pub(super) struct Draft {
    base: ProjectSettings,
    values: ProjectSettings,
    error: Option<&'static str>,
    options: options::Panel,
}

impl Draft {
    pub(super) fn dirty(&self) -> bool {
        self.base != self.values || self.options.editing_map()
    }
}

pub(in crate::app) fn settings_error(err: &StoreError, scenes: bool) -> &'static str {
    if err.is_project_conflict() {
        "Project changed on disk. Reopen it before saving."
    } else if matches!(err,StoreError::Io(e) if e.kind()==std::io::ErrorKind::AlreadyExists) {
        "A scene with that name already exists. Choose another name."
    } else if matches!(err, StoreError::Io(_)) {
        "Could not write project files. Check access and try again."
    } else if scenes {
        "Check the scene name, registered files and build order. Your changes are still here."
    } else {
        "Check the project file and graphics settings. Your changes are still here."
    }
}

fn choose<T: Copy + PartialEq>(ui: &mut Ui, label: &str, value: &mut T, choices: &[(T, &str)]) {
    let field = ui.label(label);
    let current = choices
        .iter()
        .find(|(v, _)| v == value)
        .map_or("Custom", |(_, name)| *name);
    egui::ComboBox::from_id_salt(label)
        .width(135.)
        .selected_text(current)
        .show_ui(ui, |ui| {
            for &(v, name) in choices {
                ui.selectable_value(value, v, name);
            }
        })
        .response
        .labelled_by(field.id);
    ui.end_row();
}

fn graphics(ui: &mut Ui, values: &mut ProjectSettings) {
    choose(
        ui,
        "Tone mapping",
        &mut values.tone_map,
        &[(ToneMapMode::Aces, "ACES"), (ToneMapMode::Off, "Off")],
    );
    let exposure = ui.label("Exposure");
    ui.add(
        egui::DragValue::new(&mut values.exposure)
            .range(MIN_EXPOSURE..=MAX_EXPOSURE)
            .clamp_existing_to_range(false)
            .speed(0.05)
            .suffix("×"),
    )
    .labelled_by(exposure.id);
    ui.end_row();
    let bias = ui.label("LOD bias");
    ui.add(
        egui::DragValue::new(&mut values.lod_bias)
            .speed(0.05)
            .suffix("×"),
    )
    .labelled_by(bias.id)
    .on_hover_text("Non-positive values use the first available detail level");
    ui.end_row();
}

fn quality(ui: &mut Ui, values: &mut ProjectSettings) {
    let q = &mut values.quality;
    choose(
        ui,
        "Preset",
        &mut q.preset,
        &[
            (None, "Automatic"),
            (Some(QualityPreset::Low), "Low"),
            (Some(QualityPreset::Medium), "Medium"),
            (Some(QualityPreset::High), "High"),
        ],
    );
    choose(
        ui,
        "MSAA",
        &mut q.msaa,
        &[(None, "Automatic"), (Some(1), "Off"), (Some(4), "4×")],
    );
    choose(
        ui,
        "Shadow size",
        &mut q.shadow_resolution,
        &[
            (None, "Automatic"),
            (Some(256), "256"),
            (Some(512), "512"),
            (Some(1024), "1024"),
            (Some(2048), "2048"),
            (Some(4096), "4096"),
            (Some(8192), "8192"),
        ],
    );
    ui.label("LOD scale");
    ui.horizontal(|ui| {
        let mut custom = q.lod_scale.is_some();
        if ui.checkbox(&mut custom, "Override").changed() {
            q.lod_scale = custom.then(|| q.resolve(1).lod_scale);
        }
        if let Some(scale) = &mut q.lod_scale {
            ui.add(
                egui::DragValue::new(scale)
                    .range(0.05..=10.)
                    .clamp_existing_to_range(false)
                    .speed(0.05)
                    .suffix("×"),
            );
        }
    });
    ui.end_row();
}

impl EditorApp<'_> {
    pub(super) fn project_settings(&mut self, ui: &mut Ui) {
        let Some(project) = self.state.project.as_ref() else {
            return;
        };
        let p = project.manifest();
        let editable = !self.state.is_playing() && !self.windows.exporting();
        let mut save = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            if let Some(draft) = &self.windows.draft {
                save = ui
                    .add_enabled(
                        editable && draft.dirty() && !draft.options.editing_map(),
                        egui::Button::new("Save Project Settings"),
                    )
                    .clicked();
                cancel = ui
                    .add_enabled(!draft.options.editing_map(), egui::Button::new("Cancel"))
                    .on_hover_text("Discard project settings edits")
                    .clicked();
                if draft.dirty() {
                    ui.colored_label(GOLD, "Unsaved");
                }
                if draft.options.editing_map() {
                    ui.colored_label(MUTED, "Input   Create the file or discard the map first.");
                }
            } else if ui
                .add_enabled(editable, egui::Button::new("Edit Settings"))
                .clicked()
            {
                let base = ProjectSettings::from(p);
                self.windows.monitor = None;
                self.windows.draft = Some(Draft {
                    values: base.clone(),
                    base,
                    error: None,
                    options: Default::default(),
                });
            }
            if !editable {
                ui.colored_label(MUTED, "Stop Play or wait for export to edit");
            } else if let Some(error) = self.windows.draft.as_ref().and_then(|d| d.error) {
                ui.colored_label(GOLD, error);
            } else if self.windows.draft.is_none() {
                ui.colored_label(MUTED, "Changes are saved to project.xgc");
            }
        });
        ui.separator();
        let mut scenes = false;
        let draft = &mut self.windows.draft;
        let device = self
            .viewport
            .as_ref()
            .map(|v| v.context.scene_sample_count());
        self.windows.project.show(
            ui,
            &[
                (
                    "Project",
                    &[
                        "Project name",
                        "Game ID",
                        "Startup scene",
                        "Scene List",
                        "Build order",
                    ],
                ),
                (
                    "Content",
                    &[
                        "Models",
                        "Textures",
                        "Audio",
                        "Shaders",
                        "Prefabs",
                        "Scripts",
                        "Search path",
                    ],
                ),
                (
                    "Input",
                    &[
                        "Input map",
                        "Bindings",
                        "Actions",
                        "Axes",
                        "Controller Monitor",
                        "Gamepad",
                        "Dead zone",
                    ],
                ),
                ("Graphics", &["Tone mapping", "Exposure", "LOD bias"]),
                ("Quality", &["Preset", "MSAA", "Shadow size", "LOD scale"]),
                ("Physics", &["Collision", "Layers", "Mask", "Filter"]),
            ],
            |ui, group| match group {
                0 => {
                    if let Some(d) = draft {
                        ui.horizontal(|ui| {
                            ui.add_sized([105., 24.], egui::Label::new("Project name"));
                            ui.add_enabled(
                                editable,
                                egui::TextEdit::singleline(&mut d.values.name)
                                    .desired_width(ui.available_width().min(300.)),
                            );
                        });
                    } else {
                        field(ui, "Project name", &p.name);
                    }
                    field(ui, "Game ID", &p.game_id);
                    field(ui, "Startup scene", &p.scene_catalog.entry_scene);
                    scenes = ui.button("Open Scene List").clicked();
                }
                1 | 2 | 5 if draft.is_some() => {
                    if let Some(d) = draft {
                        ui.add_enabled_ui(editable, |ui| match group {
                            1 => options::content(ui, &mut d.values),
                            2 => d.options.input(ui, project, &mut d.values),
                            _ => d.options.physics(ui, &mut d.values.layers),
                        });
                    }
                }
                1 => {
                    let c = &p.content;
                    for (name, value) in [
                        ("Models", &c.models),
                        ("Textures", &c.textures),
                        ("Audio", &c.audio),
                        ("Prefabs", &c.prefabs),
                        ("Scripts", &c.scripts),
                    ] {
                        field(ui, name, value);
                    }
                    field(ui, "Shaders", c.shaders.as_deref().unwrap_or("Not set"));
                    for path in &p.search_paths {
                        field(ui, "Search path", path);
                    }
                }
                2 => {
                    field(ui, "Input map", p.input.as_deref().unwrap_or("Not set"));
                    controller::show(ui, project, &mut self.windows.monitor);
                }
                5 => options::layers_overview(ui, &p.layers),
                _ => {
                    if let Some(d) = draft {
                        ui.add_enabled_ui(editable, |ui| {
                            egui::Grid::new("render-settings")
                                .min_col_width(105.)
                                .spacing(egui::vec2(8., 5.))
                                .show(ui, |ui| {
                                    if group == 3 {
                                        graphics(ui, &mut d.values);
                                    } else {
                                        quality(ui, &mut d.values);
                                    }
                                });
                        });
                    } else if group == 3 {
                        field(
                            ui,
                            "Tone mapping",
                            if p.render.tone_map == ToneMapMode::Aces {
                                "ACES"
                            } else {
                                "Off"
                            },
                        );
                        field(ui, "Exposure", p.render.exposure);
                        field(ui, "LOD bias", p.render.lod_bias);
                    } else {
                        field(
                            ui,
                            "Preset",
                            p.quality
                                .preset
                                .map_or_else(|| "Automatic".into(), |v| format!("{v:?}")),
                        );
                        field(
                            ui,
                            "MSAA",
                            p.quality
                                .msaa
                                .map_or_else(|| "Automatic".into(), |v| format!("{v}×")),
                        );
                        field(
                            ui,
                            "Shadow size",
                            p.quality
                                .shadow_resolution
                                .map_or_else(|| "Automatic".into(), |v| v.to_string()),
                        );
                        field(
                            ui,
                            "LOD scale",
                            p.quality
                                .lod_scale
                                .map_or_else(|| "Automatic".into(), |v| format!("{v}×")),
                        );
                    }
                    if group == 4 {
                        if let Some(samples) = device {
                            let q = draft
                                .as_ref()
                                .map_or(p.quality, |d| d.values.quality)
                                .resolve(samples);
                            ui.colored_label(
                                MUTED,
                                format!(
                                    "Defaults   MSAA {}×   Shadow {}   LOD {}×",
                                    q.msaa, q.shadow_resolution, q.lod_scale
                                ),
                            )
                            .on_hover_text(
                                "Resolved for this device. Lights can override the shadow size.",
                            );
                        }
                    }
                }
            },
        );
        if cancel {
            self.windows.draft = None;
            self.status = Some("Project settings edits canceled".into());
        } else if save && editable {
            self.save_project_settings(ui.ctx());
        } else if scenes {
            self.request_scene_manager();
        }
    }

    fn save_project_settings(&mut self, ctx: &egui::Context) {
        let (Some(draft), Some(session)) = (&mut self.windows.draft, &mut self.state.project)
        else {
            return;
        };
        let name = &draft.values.name;
        if name.trim().is_empty() || name.chars().any(char::is_control) {
            draft.error = Some("Enter a project name without control characters.");
            return;
        }
        let graphics_changed = draft.values.exposure != draft.base.exposure
            || draft.values.lod_bias != draft.base.lod_bias
            || draft.values.tone_map != draft.base.tone_map
            || draft.values.quality != draft.base.quality;
        let input_changed = draft.base.input != draft.values.input;
        let folders_changed = draft.base.content != draft.values.content
            || draft.base.search_paths != draft.values.search_paths;
        if let Err(reason) = draft.check_options(session) {
            draft.error = Some(reason);
            return;
        }
        if let Err(err) = session.edit_settings(&draft.values) {
            draft.error = Some(settings_error(&err, false));
            return;
        }
        self.windows.draft = None;
        if folders_changed {
            self.refresh_assets();
            self.source_audition = Default::default();
        }
        if graphics_changed || folders_changed {
            self.reset_asset_renderer();
        }
        if input_changed || folders_changed {
            self.game.invalidate();
            if let Some(canvas) = &mut self.hud {
                match crate::app::hud::load_text(&self.state, canvas.text.language) {
                    Ok(text) => canvas.text = text,
                    Err(_) => self.hud = None,
                }
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.window_title()));
        self.status = Some("Project settings saved".into());
    }
}
