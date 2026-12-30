//! 场景灯光是有序环境数据。槽位直接读取渲染器结果，修改顺序不创建实体。
use crate::{app::theme::*, EditorState};
use eframe::egui::{self, Ui};
use std::path::PathBuf;
use xgc_render::{light_slots, LightSlot, MAX_LIGHTS};
use xgc_world::{LightKind, SceneEnvironment, SceneLight};

mod check;

#[derive(Default)]
pub(super) struct Panel {
    check: Option<Box<check::Check>>,
    selected: usize,
    source: Option<Box<SceneEnvironment>>,
    draft: Option<Box<Draft>>,
}
struct Draft {
    path: Option<PathBuf>,
    before: SceneEnvironment,
    data: SceneEnvironment,
    index: usize,
    remove: bool,
}

enum Outcome {
    Editing,
    Cancelled,
    Applied,
}

fn description(light: &SceneLight, slot: Option<&LightSlot>) -> String {
    if !light.is_active() {
        return "Off".into();
    }
    let Some(slot) = slot else {
        return "Over limit".into();
    };
    if light.kind == LightKind::Point && !(light.range.is_finite() && light.range > 0.) {
        return format!("{}   No range", slot.index + 1);
    }
    format!("Slot {}", slot.index + 1)
}
fn problem(l: &SceneLight, slot: Option<&LightSlot>) -> Option<&'static str> {
    if !l.is_active() {
        Some("Intensity is zero or negative. This light uses no slot.")
    } else if slot.is_none() {
        Some("Outside the light budget. Move it up or disable an earlier light.")
    } else if l.kind == LightKind::Point && !(l.range.is_finite() && l.range > 0.) {
        Some("No point light range. This still uses a slot.")
    } else if l.color == [0.; 3] {
        Some("Black light contributes no color.")
    } else {
        None
    }
}
fn commit(state: &mut EditorState, env: SceneEnvironment) {
    if !state.is_playing() && state.world.environment() != &env {
        let snapshot = state.world.world_data();
        state.world.set_environment(env);
        state.record_undo(snapshot);
    }
}

impl Panel {
    pub(super) fn pending(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if let Some(d) = &mut self.draft {
            match d.draw(ui, state) {
                Outcome::Editing => return,
                Outcome::Cancelled => {}
                Outcome::Applied => {
                    let env = state.world().environment();
                    self.selected = d.index.min(env.lights.len().saturating_sub(1));
                    self.source = Some(Box::new(env.clone()));
                }
            }
            self.draft = None;
            ui.ctx().request_repaint();
            return;
        }
        let env = state.world().environment();
        let slots = light_slots(env);
        let overflow = env
            .lights
            .iter()
            .zip(&slots)
            .filter(|(l, s)| l.is_active() && s.is_none())
            .count();
        if self.source.as_deref() != Some(env) {
            self.selected = env
                .lights
                .iter()
                .zip(&slots)
                .position(|(l, s)| problem(l, s.as_ref()).is_some() && l.is_active())
                .unwrap_or(0);
            self.source = Some(Box::new(env.clone()));
        }
        let editable = !state.is_playing();
        let mut edit = false;
        let mut add = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "Light slots   {} / {MAX_LIGHTS}",
                slots.iter().flatten().count()
            ));
            if overflow > 0 {
                ui.colored_label(GOLD, format!("{overflow} over limit"));
            }
            ui.separator();
            if editable {
                if ui.button("Check Camera").clicked() {
                    self.check = Some(Default::default());
                    ui.ctx().request_repaint();
                }
                edit = ui.button("Edit Lighting").clicked();
                if ui.button("Add Point").clicked() {
                    add = Some(LightKind::Point);
                }
                if ui.button("Add Directional").clicked() {
                    add = Some(LightKind::Directional);
                }
            } else {
                ui.colored_label(MUTED, "Play copy   Read only");
            }
        });
        if edit || add.is_some() {
            let mut data = env.clone();
            let mut index = self.selected;
            if let Some(kind) = add {
                index = data.lights.len();
                let point = kind == LightKind::Point;
                data.lights.push(SceneLight {
                    name: format!(
                        "{} {}",
                        if point {
                            "Point Light"
                        } else {
                            "Directional Light"
                        },
                        index + 1
                    ),
                    kind,
                    position: if point { [0., 3., 0.] } else { [0.; 3] },
                    casts_shadow: !point,
                    ..Default::default()
                });
            }
            self.draft = Some(Box::new(Draft {
                data,
                before: env.clone(),
                path: state.path().map(ToOwned::to_owned),
                index,
                remove: false,
            }));
            ui.ctx().request_repaint();
            return;
        }
        ui.separator();
        let h = ui.available_height().max(90.);
        let width = (ui.available_width() * 0.42).clamp(185., 355.);
        let mut change = None;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(width, h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(width);
                    egui::ScrollArea::vertical()
                        .id_salt("lights")
                        .show(ui, |ui| self.list(ui, env, &slots, width));
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                egui::ScrollArea::vertical()
                    .id_salt("light-details")
                    .show(ui, |ui| {
                        change = self.details(ui, env, &slots, editable);
                    });
            });
        });
        if let Some(to) = change {
            let mut next = env.clone();
            let moved = next.lights.remove(self.selected);
            next.lights.insert(to, moved);
            self.selected = to;
            self.source = Some(Box::new(next.clone()));
            commit(state, next);
            ui.ctx().request_repaint();
        }
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        env: &SceneEnvironment,
        slots: &[Option<LightSlot>],
        width: f32,
    ) {
        if env.lights.is_empty() {
            ui.colored_label(MUTED, "No lights in this scene.");
        }
        for (i, (l, slot)) in env.lights.iter().zip(slots).enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    let active = i == self.selected;

                    let label = if l.name.is_empty() {
                        "(unnamed)"
                    } else {
                        &l.name
                    };
                    let button = egui::Button::new(label).selected(active).truncate();
                    if ui
                        .add_sized([width - 109., 22.], button)
                        .on_hover_text(label)
                        .clicked()
                    {
                        self.selected = i;
                    }
                    let color = if !l.is_active() {
                        MUTED
                    } else if problem(l, slot.as_ref()).is_some() {
                        GOLD
                    } else {
                        GREEN
                    };
                    ui.colored_label(color, description(l, slot.as_ref()));
                });
            });
        }
    }
    fn details(
        &self,
        ui: &mut Ui,
        env: &SceneEnvironment,
        slots: &[Option<LightSlot>],
        editable: bool,
    ) -> Option<usize> {
        let mut change = None;
        let i = self.selected;
        if let Some(l) = env.lights.get(i) {
            let slot = slots[i].as_ref();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&l.name);
                ui.colored_label(MUTED, format!("{:?}   #{}", l.kind, i + 1));
                ui.colored_label(
                    if slot.is_some() { GREEN } else { GOLD },
                    description(l, slot),
                );
            });
            if let Some(hint) = problem(l, slot) {
                ui.colored_label(GOLD, hint);
            }
            if editable {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(i > 0, egui::Button::new("Make First"))
                        .on_hover_text("Move to the first slot in scene order")
                        .clicked()
                    {
                        change = Some(0);
                    }
                    if ui
                        .add_enabled(i > 0, egui::Button::new("Earlier"))
                        .clicked()
                    {
                        change = Some(i - 1);
                    }
                    if ui
                        .add_enabled(i + 1 < env.lights.len(), egui::Button::new("Later"))
                        .clicked()
                    {
                        change = Some(i + 1);
                    }
                });
            }
            ui.label(format!(
                "Intensity   {:.3}     RGB   {}",
                l.intensity,
                values(l.color)
            ));
            match l.kind {
                LightKind::Point => ui.label(format!(
                    "Position   {}      Range   {:.2} m",
                    values(l.position),
                    l.range
                )),
                LightKind::Directional => {
                    ui.label(format!("Direction   {}", values(l.normalized_direction())))
                }
            };
            let status = if !l.casts_shadow {
                "Off"
            } else if slot.is_some_and(|s| s.shadow) {
                "Assigned"
            } else {
                "Not assigned"
            };
            ui.label(format!("Shadow slot   {status}")).on_hover_text(
                "First eligible light of each kind. Quality settings can still disable shadows.",
            );
            ui.separator();
        }
        ui.colored_label(MUTED, format!("Ambient RGB   {}", values(env.ambient)));
        change
    }
}

fn values([x, y, z]: [f32; 3]) -> String {
    format!("{x:.2}   {y:.2}   {z:.2}")
}
fn triple(ui: &mut Ui, label: &str, values: &mut [f32; 3], min: f32) {
    ui.push_id(label, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([102., 20.], egui::Label::new(label));
            for v in values {
                ui.add(
                    egui::DragValue::new(v)
                        .speed(0.01)
                        .range(min..=f32::MAX)
                        .clamp_existing_to_range(false),
                );
            }
        });
    });
}

impl Draft {
    fn draw(&mut self, ui: &mut Ui, state: &mut EditorState) -> Outcome {
        let issue = if state.is_playing() {
            Some("Stop Play to edit lighting.")
        } else if state.path() != self.path.as_deref() {
            Some("Return to the original scene.")
        } else if state.world().environment() != &self.before {
            Some("Lighting changed. Restore the original or cancel.")
        } else if !self.remove
            && self
                .data
                .lights
                .get(self.index)
                .is_some_and(|l| l.name.trim().is_empty())
        {
            Some("Enter a light name.")
        } else {
            None
        };
        let mut apply = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Scene lighting");
            apply = ui
                .add_enabled(
                    issue.is_none() && (self.remove || self.data != self.before),
                    egui::Button::new("Apply Lighting").fill(ACTIVE),
                )
                .clicked();
            cancel = ui.button("Cancel Lighting").clicked();
            if self.index < self.before.lights.len() {
                let action = if self.remove {
                    "Keep Light"
                } else {
                    "Remove Light"
                };
                if ui.button(action).clicked() {
                    self.remove = !self.remove;
                }
            }
        });
        if cancel {
            return Outcome::Cancelled;
        }
        if apply {
            if self.remove {
                self.data.lights.remove(self.index);
            }
            commit(state, self.data.clone());
            return Outcome::Applied;
        }
        if let Some(msg) = issue {
            ui.colored_label(GOLD, msg);
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("lighting-form")
            .show(ui, |ui| {
                triple(ui, "Ambient RGB", &mut self.data.ambient, 0.);
                if self.remove {
                    ui.colored_label(
                        GOLD,
                        format!(
                            "Apply to remove #{}   {}",
                            self.index + 1,
                            self.before.lights[self.index].name
                        ),
                    );
                    return;
                }
                if let Some(l) = self.data.lights.get_mut(self.index) {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut l.name)
                                .desired_width(158.)
                                .hint_text("Light name"),
                        );
                        ui.selectable_value(&mut l.kind, LightKind::Point, "Point");
                        ui.selectable_value(&mut l.kind, LightKind::Directional, "Directional");
                    });
                    triple(ui, "Color RGB", &mut l.color, 0.);
                    match l.kind {
                        LightKind::Point => triple(ui, "Position", &mut l.position, f32::MIN),
                        LightKind::Directional => {
                            triple(ui, "Direction", &mut l.direction, f32::MIN)
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Intensity");
                        ui.add(
                            egui::DragValue::new(&mut l.intensity)
                                .speed(0.01)
                                .range(0. ..=f32::MAX)
                                .clamp_existing_to_range(false),
                        );
                        if l.kind == LightKind::Point {
                            ui.label("Range");
                            ui.add(
                                egui::DragValue::new(&mut l.range)
                                    .speed(0.1)
                                    .range(0. ..=f32::MAX)
                                    .clamp_existing_to_range(false)
                                    .suffix(" m"),
                            );
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut l.casts_shadow, "Cast Shadows");
                        ui.label("Resolution");
                        ui.add_enabled(
                            l.casts_shadow,
                            egui::DragValue::new(&mut l.shadow_resolution)
                                .speed(32.)
                                .range(0..=8192)
                                .clamp_existing_to_range(false),
                        );
                        if l.shadow_resolution == 0 {
                            ui.colored_label(MUTED, "Default");
                        }
                    });
                    let slots = light_slots(&self.data);
                    if let Some(hint) =
                        problem(&self.data.lights[self.index], slots[self.index].as_ref())
                    {
                        ui.colored_label(GOLD, hint);
                    }
                }
            });
        Outcome::Editing
    }
}
