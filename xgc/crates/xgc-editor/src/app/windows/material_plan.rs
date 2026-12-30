//! 面板只产生世界命令。审阅时冻结实体与来源，避免选择变化后把同一批值写给别人。
use super::{egui, Ui, BLUE, GOLD, GREEN, MUTED};
use crate::EditorState;
use std::path::{Path, PathBuf};
use xgc_base::EntityId;
use xgc_world::{Command, Component, FieldPreview, Material, Name, Plan, Value};

#[derive(Default)]
pub(super) struct Panel {
    input: Input,
    review: Option<Review>,
    notice: Option<Result<String, String>>,
}

struct Input {
    property: usize,
    number: f32,
    rgba: [f32; 4],
    inherit: bool,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            property: 0,
            number: 0.5,
            rgba: [1.; 4],
            inherit: false,
        }
    }
}

const LABELS: [&str; 3] = ["Roughness", "Metallic", "Base Color"];
impl Input {
    fn edit(&self) -> (&'static str, Value) {
        match (self.property, self.inherit) {
            (2, _) => ("base_color", Value::Vec4(self.rgba.map(f64::from))),
            (0, true) => ("roughness_override", Value::Bool(false)),
            (_, true) => ("metallic_override", Value::Bool(false)),
            (0, false) => ("roughness", Value::F64(self.number.into())),
            _ => ("metallic", Value::F64(self.number.into())),
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, label) in LABELS.iter().enumerate() {
                ui.selectable_value(&mut self.property, i, *label);
            }
            ui.separator();
            if self.property == 2 {
                for (name, v) in ["R", "G", "B", "A"].into_iter().zip(&mut self.rgba) {
                    ui.label(name);
                    ui.add(egui::DragValue::new(v).speed(0.01).range(0.0..=1.0));
                }
            } else {
                ui.checkbox(&mut self.inherit, "Inherit").on_hover_text(
                    "Use the material asset or model without erasing the stored number",
                );
                if !self.inherit {
                    ui.add(egui::Slider::new(&mut self.number, 0.0..=1.0).max_decimals(3));
                }
            }
        });
    }
}

struct Review {
    targets: Vec<(EntityId, String, Material)>,
    path: Option<PathBuf>,
    plan: Plan,
    changes: Vec<(usize, FieldPreview)>,
}

fn selection(state: &EditorState) -> &[EntityId] {
    if state.group().is_empty() {
        state.selected.as_slice()
    } else {
        state.group()
    }
}

fn material(state: &EditorState, id: EntityId) -> Option<&Material> {
    let world = state.world();
    world.get::<Material>(world.key(id)?)
}

fn name(state: &EditorState, id: EntityId) -> String {
    let world = state.world();
    world
        .key(id)
        .and_then(|key| world.get::<Name>(key))
        .map_or_else(|| format!("#{id}"), |n| format!("#{id}  {}", n.value))
}

fn available(state: &EditorState) -> Result<&[EntityId], String> {
    if state.is_playing() {
        return Err("Stop Play to edit scene materials.".into());
    }
    if state.inspector_pin().is_some() {
        return Err("Unlock the Inspector before editing the selection.".into());
    }
    let ids = selection(state);
    if ids.is_empty() {
        return Err("Select objects with a Material component in the Hierarchy.".into());
    }
    if let Some(id) = ids.iter().find(|id| material(state, **id).is_none()) {
        return Err(format!(
            "Missing Material on #{}. Select only objects with materials.",
            id
        ));
    }
    Ok(ids)
}

fn verify_file(state: &EditorState) -> Result<(), String> {
    if let Some(file) = &state.file {
        if let (Some(project), Some(scene)) = (&state.project, state.current_scene()) {
            if project.canonical_scene_path(scene).ok().as_ref() != Some(&file.path)
                || project.ensure_native_plugins_unchanged().is_err()
            {
                return Err("Project sources changed. Reopen the project before applying.".into());
            }
        }
        if !std::fs::read(&file.path).is_ok_and(|bytes| bytes == file.bytes) {
            return Err(
                "Scene changed on disk. Draft kept. Resolve the file conflict and review again."
                    .into(),
            );
        }
    }
    Ok(())
}

impl Review {
    fn build(state: &EditorState, input: &Input) -> Result<Self, String> {
        let ids = available(state)?;
        verify_file(state)?;
        let (field, value) = input.edit();
        let world = state.world();
        let commands = ids
            .iter()
            .map(|&entity| Command::SetField {
                entity,
                component: Material::ID,
                field: field.into(),
                value: value.clone(),
            })
            .collect();
        let mut plan = world.plan(commands);
        if !plan.is_valid() {
            return Err("Invalid material edit. Check all selected objects.".into());
        }
        let mut changes = Vec::new();
        let mut previews = world
            .preview_fields(&plan)
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or("Could not review the entire selection.")?
            .into_iter()
            .enumerate();
        // 每个目标只写一个字段。当前数值相同但覆盖开关不同仍然需要写入。
        plan.commands.retain(|_| {
            if let Some((index, diff)) = previews.next() {
                if diff.before != diff.after || diff.linked.is_some() {
                    changes.push((index, diff));
                    return true;
                }
            }
            false
        });
        if changes.is_empty() {
            return Err("Selected materials already match.".into());
        }
        let targets = ids
            .iter()
            .map(|&id| (id, name(state, id), material(state, id).unwrap().clone()))
            .collect();
        Ok(Self {
            targets,
            path: state.path().map(Path::to_owned),
            plan,
            changes,
        })
    }
    fn current(&self, state: &EditorState) -> Result<(), String> {
        let ids = available(state)?;
        if self.path.as_deref() != state.path()
            || state.world().revision() != self.plan.base_revision
            || ids.len() != self.targets.len()
            || self
                .targets
                .iter()
                .zip(ids)
                .any(|((target, label, old), id)| {
                    target != id || material(state, *id) != Some(old) || name(state, *id) != *label
                })
        {
            return Err(
                "Scene or selection changed. Cancel Review and check the targets again.".into(),
            );
        }
        Ok(())
    }
}
fn display(value: &Value) -> String {
    match value {
        Value::Bool(true) => "Override".into(),
        Value::Bool(false) => "Inherit".into(),
        Value::F64(n) => (*n as f32).to_string(),
        Value::Vec4(v) => v.map(|x| (x as f32).to_string()).join("  "),
        _ => format!("{value:?}"),
    }
}

impl Panel {
    pub(super) fn pending(&self) -> bool {
        self.review.is_some()
    }
    pub(super) fn draw(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if let Some(review) = &self.review {
            let current = review.current(state);
            let mut cancel = false;
            let mut applied = false;
            ui.horizontal_wrapped(|ui| {
                let summary = format!("{}    {} of {} selected", LABELS[self.input.property], review.changes.len(), review.targets.len());
                ui.strong(summary);
                ui.colored_label(MUTED, format!("Revision {}", review.plan.base_revision));
                let copy = ui.add_enabled(current.is_ok(), egui::Button::new("Copy Commands"))
                    .on_hover_text("Copy edit.plan arguments. Verify the scene, revision and targets in the receiving session.");
                if copy.clicked() {
                    self.notice = Some(verify_file(state).map(|()| {
                        let args = serde_json::json!({"commands":review.plan.commands});
                        ui.ctx().copy_text(args.to_string());
                        "Copied edit.plan arguments".into()
                    }));
                }
                cancel = ui.button("Cancel Review").clicked();
            });
            if cancel {
                self.review = None;
                self.notice = None;
                return;
            }
            ui.horizontal_wrapped(|ui| {
                let apply = ui.add_enabled(current.is_ok(), egui::Button::new("Apply to Draft"));
                if apply.clicked() {
                    let result = verify_file(state).and_then(|()| {
                        state.apply_edit_plan(&review.plan).map_err(|_| {
                            "Could not apply the review. Check the scene and try again.".into()
                        })
                    });
                    applied = result.is_ok();
                    self.notice = Some(result.map(|()| {
                        format!(
                            "Updated {} materials. Undo or save the scene.",
                            review.plan.len()
                        )
                    }));
                }
                ui.label("One undo step. No files or IDs written.");
            });
            if applied {
                self.review = None;
                ui.ctx().request_repaint();
                return;
            }
            if let Err(e) = current {
                ui.colored_label(GOLD, e);
            }
            if let Some(path) = review.path.as_ref() {
                ui.add(
                    egui::Label::new(format!(
                        "Save target    {}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ))
                    .truncate(),
                )
                .on_hover_text(path.display().to_string());
            } else {
                ui.label("Unsaved scene. Use Save As to write a file.");
            }
        } else {
            self.input.controls(ui);
            match available(state) {
                Ok(ids) => {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Review Changes").clicked() {
                            self.notice = None;
                            match Review::build(state, &self.input) {
                                Ok(review) => self.review = Some(review),
                                Err(e) => self.notice = Some(Err(e)),
                            }
                        }
                        ui.colored_label(
                            MUTED,
                            format!("{} selected    Scene components only", ids.len()),
                        );
                    });
                }
                Err(e) => {
                    ui.colored_label(GOLD, e);
                }
            }
        }
        if let Some(notice) = &self.notice {
            match notice {
                Ok(s) => ui.colored_label(GREEN, s),
                Err(s) => ui.colored_label(GOLD, s),
            };
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                if let Some(review) = &self.review {
                    for (command, (index, diff)) in review.plan.commands.iter().zip(&review.changes)
                    {
                        let Command::SetField { field, .. } = command else {
                            unreachable!()
                        };
                        ui.horizontal_wrapped(|ui| {
                            let label = &review.targets[*index].1;
                            ui.add_sized(
                                [ui.available_width().min(196.), 22.],
                                egui::Label::new(label).truncate(),
                            )
                            .on_hover_text(label);
                            ui.colored_label(MUTED, field);
                            ui.label(display(&diff.before));
                            ui.label("→");
                            ui.colored_label(BLUE, display(&diff.after));
                            if let Some((field, old, new)) = &diff.linked {
                                ui.colored_label(
                                    GOLD,
                                    format!("{} → {}", display(old), display(new)),
                                )
                                .on_hover_text(*field);
                            }
                        });
                    }
                } else if let Ok(ids) = available(state) {
                    for &id in ids {
                        let m = material(state, id).unwrap();
                        let (field, _) = self.input.edit();
                        let Some(value) = m.get_field(field) else {
                            continue;
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.add_sized(
                                [ui.available_width().min(196.), 22.],
                                egui::Label::new(name(state, id)).truncate(),
                            );
                            ui.colored_label(MUTED, field);
                            ui.label(display(&value));
                            if self.input.property != 2 && !self.input.inherit {
                                let enabled = if self.input.property == 0 {
                                    m.roughness_override
                                } else {
                                    m.metallic_override
                                };
                                ui.colored_label(MUTED, display(&Value::Bool(enabled)));
                            }
                            if !m.asset.is_empty() {
                                ui.add(egui::Label::new(&m.asset).truncate());
                            }
                        });
                    }
                }
            });
    }
}
