//! 编辑当前选择的状态或转场。引用按名字持久化，改名同步维护入口与所有转场端点。
use super::{
    egui, AnimationState, BTreeMap, Pick, StateMachine, TransitionCondition, TransitionDef, Ui,
    GOLD, MUTED,
};
use xgc_world::StateDef;

#[derive(Default)]
pub(super) struct Form {
    pub(super) show_parameters: bool,
    parameter: String,
    rename: Option<(usize, String)>,
}

fn key(c: &TransitionCondition) -> &str {
    match c {
        TransitionCondition::AtLeast { parameter, .. }
        | TransitionCondition::Below { parameter, .. } => parameter,
    }
}
pub(super) fn validate(data: &AnimationState, clips: &[String]) -> Result<(), &'static str> {
    let m = &data.machine;
    if !m.is_usable() {
        return Err("Choose an entry state.");
    }
    for (i, s) in m.states.iter().enumerate() {
        if s.name.trim().is_empty() || m.states[..i].iter().any(|prev| prev.name == s.name) {
            return Err("Use a unique, nonempty state name.");
        }
        if s.clip.is_empty() || clips.iter().filter(|name| **name == s.clip).count() != 1 {
            return Err("Choose a unique model clip for each state.");
        }
        if !s.speed.is_finite() {
            return Err("Use a finite speed.");
        }
    }
    for e in &m.transitions {
        if m.state_def(&e.to).is_none()
            || e.from.as_deref().is_some_and(|s| m.state_def(s).is_none())
        {
            return Err("Choose existing states for both ends of every transition.");
        }
        if !e.duration.is_finite() || e.duration < 0. {
            return Err("Use a nonnegative fade duration.");
        }
        if let Some(c) = &e.when {
            let value = match c {
                TransitionCondition::AtLeast { value, .. }
                | TransitionCondition::Below { value, .. } => *value,
            };
            if !value.is_finite() || !data.parameters.contains_key(key(c)) {
                return Err("Set a parameter and threshold for every condition.");
            }
        }
    }
    if data
        .parameters
        .iter()
        .any(|(name, value)| name.trim().is_empty() || !value.is_finite())
    {
        return Err("Check parameter names and values.");
    }
    Ok(())
}

fn rename(m: &mut StateMachine, i: usize, name: &str) {
    let old = &m.states[i].name;
    if m.initial == *old {
        m.initial = name.into();
    }
    for e in &mut m.transitions {
        if e.to == *old {
            e.to = name.into();
        }
        if e.from.as_ref() == Some(old) {
            e.from = Some(name.into());
        }
    }
    m.states[i].name = name.into();
}

impl Form {
    fn renaming(&self, m: &StateMachine) -> Option<usize> {
        self.rename
            .as_ref()
            .and_then(|(i, name)| m.states.get(*i).filter(|s| s.name != *name).map(|_| *i))
    }

    pub(super) fn pending(&self, m: &StateMachine) -> Option<&'static str> {
        if !self.parameter.is_empty() {
            Some("Add the parameter or clear its name first.")
        } else if self.renaming(m).is_some() {
            Some("Confirm the state name or revert it first.")
        } else {
            None
        }
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        data: &mut AnimationState,
        clips: &[String],
        pick: &mut Option<Pick>,
    ) {
        let m = &mut data.machine;
        // 文本还未确认时保持当前表单，不能让画布点击或页签切换吞掉输入。
        let pending = self.pending(m).is_some();
        if let Some(i) = self.renaming(m) {
            *pick = Some(Pick::State(i));
            self.show_parameters = false;
        } else if !self.parameter.is_empty() {
            self.show_parameters = true;
        }
        ui.horizontal_wrapped(|ui| {
            if pending {
                ui.disable();
            }
            if ui.button("Add State").clicked() {
                let i = m.states.len();
                let mut n = i + 1;
                while m.state_def(&format!("State {n}")).is_some() {
                    n += 1;
                }
                let name = format!("State {n}");
                if i == 0 {
                    m.initial.clone_from(&name);
                }
                m.states.push(StateDef {
                    name,
                    clip: clips[0].clone(),
                    ..Default::default()
                });
                *pick = Some(Pick::State(i));
                self.show_parameters = false;
                self.rename = None;
            }
            if ui
                .add_enabled(!m.states.is_empty(), egui::Button::new("Add Edge"))
                .clicked()
            {
                let from = match *pick {
                    Some(Pick::State(i)) if i < m.states.len() => i,
                    _ => 0,
                };
                let to = (from + 1) % m.states.len();
                *pick = Some(Pick::Edge(m.transitions.len()));
                m.transitions.push(TransitionDef {
                    from: Some(m.states[from].name.clone()),
                    to: m.states[to].name.clone(),
                    ..Default::default()
                });
                self.show_parameters = false;
            }
            ui.toggle_value(&mut self.show_parameters, "Parameters");
        });
        if self.show_parameters {
            self.parameters(ui, m, &mut data.parameters);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if pending {
                ui.disable();
            }
            egui::ComboBox::from_id_salt("state-pick")
                .selected_text("States")
                .width(85.)
                .show_ui(ui, |ui| {
                    for (i, s) in m.states.iter().enumerate() {
                        ui.selectable_value(pick, Some(Pick::State(i)), &s.name);
                    }
                });
            egui::ComboBox::from_id_salt("edge-pick")
                .selected_text("Edges")
                .width(85.)
                .show_ui(ui, |ui| {
                    for (i, e) in m.transitions.iter().enumerate() {
                        ui.selectable_value(
                            pick,
                            Some(Pick::Edge(i)),
                            format!("#{}   {}", i + 1, super::ends(e)),
                        );
                    }
                });
        });
        ui.separator();
        match *pick {
            Some(Pick::State(i)) if i < m.states.len() => {
                ui.push_id(("state", i), |ui| self.node(ui, m, i, clips, pick));
            }
            Some(Pick::Edge(i)) if i < m.transitions.len() => {
                self.rename = None;
                ui.push_id(("edge", i), |ui| edge(ui, m, i, &data.parameters, pick));
            }
            _ => {
                self.rename = None;
                ui.colored_label(MUTED, "Select a state or a numbered transition.");
            }
        }
    }

    fn node(
        &mut self,
        ui: &mut Ui,
        m: &mut StateMachine,
        i: usize,
        clips: &[String],
        pick: &mut Option<Pick>,
    ) {
        if self.rename.as_ref().is_none_or(|(n, _)| *n != i) {
            self.rename = Some((i, m.states[i].name.clone()));
        }
        let name = &mut self.rename.as_mut().unwrap().1;
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(name).desired_width(114.));
            let next = name.trim();
            if ui
                .add_enabled(
                    !next.is_empty() && m.state_def(next).is_none(),
                    egui::Button::new("Rename"),
                )
                .clicked()
            {
                rename(m, i, next);
                name.clone_from(&m.states[i].name);
            }
            if *name != m.states[i].name && ui.button("Revert").clicked() {
                name.clone_from(&m.states[i].name);
            }
        });
        let s = &mut m.states[i];
        ui.horizontal_wrapped(|ui| {
            ui.label("Clip");
            egui::ComboBox::from_id_salt("clip")
                .selected_text(&s.clip)
                .truncate()
                .width(120.)
                .show_ui(ui, |ui| {
                    for clip in clips {
                        ui.selectable_value(&mut s.clip, clip.clone(), clip);
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Speed");
            ui.add(egui::DragValue::new(&mut s.speed).speed(0.01));
            ui.checkbox(&mut s.looping, "Loop");
        });
        let entry = m.initial == s.name;
        let name = s.name.clone();
        let in_use = m
            .transitions
            .iter()
            .any(|e| e.from.as_ref() == Some(&s.name) || e.to == s.name);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!entry, egui::Button::new("Set Entry"))
                .clicked()
            {
                m.initial.clone_from(&name);
            }
            if ui
                .add_enabled(
                    !entry && !in_use && self.renaming(m).is_none(),
                    egui::Button::new("Delete State"),
                )
                .on_disabled_hover_text("Move entry and remove connected transitions first")
                .clicked()
            {
                m.states.remove(i);
                *pick = None;
                self.rename = None;
            }
        });
    }

    fn parameters(&mut self, ui: &mut Ui, m: &StateMachine, params: &mut BTreeMap<String, f32>) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.parameter)
                    .desired_width(112.)
                    .hint_text("Parameter name"),
            );
            let name = self.parameter.trim();
            if ui
                .add_enabled(
                    !name.is_empty() && !params.contains_key(name),
                    egui::Button::new("Add Parameter"),
                )
                .clicked()
            {
                params.insert(name.to_owned(), 0.);
                self.parameter.clear();
            }
        });
        let mut remove = None;
        for (name, value) in params.iter_mut() {
            let used = m
                .transitions
                .iter()
                .any(|e| e.when.as_ref().is_some_and(|c| key(c) == name));
            ui.push_id(name, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(name);
                    ui.add(egui::DragValue::new(value).speed(0.01));
                    if ui
                        .add_enabled(!used, egui::Button::new("Delete"))
                        .on_disabled_hover_text("Used by a transition")
                        .clicked()
                    {
                        remove = Some(name.clone());
                    }
                })
            });
        }
        if let Some(name) = remove {
            params.remove(&name);
        }
    }
}

fn edge(
    ui: &mut Ui,
    m: &mut StateMachine,
    i: usize,
    params: &BTreeMap<String, f32>,
    pick: &mut Option<Pick>,
) {
    let e = &mut m.transitions[i];
    ui.horizontal_wrapped(|ui| {
        ui.label("From");
        egui::ComboBox::from_id_salt("from")
            .selected_text(e.from.as_deref().unwrap_or("Any State"))
            .truncate()
            .width(82.)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut e.from, None, "Any State");
                for s in &m.states {
                    ui.selectable_value(&mut e.from, Some(s.name.clone()), &s.name);
                }
            });
        ui.label("To");
        egui::ComboBox::from_id_salt("to")
            .selected_text(&e.to)
            .truncate()
            .width(82.)
            .show_ui(ui, |ui| {
                for s in &m.states {
                    ui.selectable_value(&mut e.to, s.name.clone(), &s.name);
                }
            });
    });
    let old = match e.when {
        None => 0,
        Some(TransitionCondition::AtLeast { .. }) => 1,
        Some(TransitionCondition::Below { .. }) => 2,
    };
    let mut mode = old;
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut mode, 0, "Always");
        ui.selectable_value(&mut mode, 1, "At Least");
        ui.selectable_value(&mut mode, 2, "Below");
    });
    if mode != old {
        let (parameter, value) = match e.when.take() {
            Some(
                TransitionCondition::AtLeast { parameter, value }
                | TransitionCondition::Below { parameter, value },
            ) => (parameter, value),
            None => (params.keys().next().cloned().unwrap_or_default(), 0.),
        };
        e.when = match mode {
            1 => Some(TransitionCondition::AtLeast { parameter, value }),
            2 => Some(TransitionCondition::Below { parameter, value }),
            _ => None,
        };
    }
    if let Some(
        TransitionCondition::AtLeast { parameter, value }
        | TransitionCondition::Below { parameter, value },
    ) = &mut e.when
    {
        if params.is_empty() {
            ui.colored_label(GOLD, "Add a parameter first.");
        }
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("parameter")
                .selected_text(if parameter.is_empty() {
                    "Parameter"
                } else {
                    parameter.as_str()
                })
                .width(95.)
                .truncate()
                .show_ui(ui, |ui| {
                    for name in params.keys() {
                        ui.selectable_value(parameter, name.clone(), name);
                    }
                });
            ui.label(if mode == 1 { ">=" } else { "<" });
            ui.add(egui::DragValue::new(value).speed(0.01));
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Fade");
        ui.add(
            egui::DragValue::new(&mut e.duration)
                .speed(0.005)
                .range(0. ..=f32::MAX)
                .clamp_existing_to_range(false)
                .suffix(" s"),
        );
        if e.duration == 0. {
            ui.colored_label(MUTED, "Layer default");
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(i > 0, egui::Button::new("Earlier"))
            .clicked()
        {
            m.transitions.swap(i, i - 1);
            *pick = Some(Pick::Edge(i - 1));
        }
        if ui
            .add_enabled(i + 1 < m.transitions.len(), egui::Button::new("Later"))
            .clicked()
        {
            m.transitions.swap(i, i + 1);
            *pick = Some(Pick::Edge(i + 1));
        }
        if ui.button("Delete Edge").clicked() {
            m.transitions.remove(i);
            *pick = None;
        }
    });
}
