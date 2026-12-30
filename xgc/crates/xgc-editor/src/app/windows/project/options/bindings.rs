//! 新建或编辑映射副本。文件和工程清单分别确认，任何错误都保留当前绑定。
use super::{bindings, read_input};
use crate::app::theme::*;
use eframe::egui::{self, Ui};
use xgc_sim::{
    Binding, BindingTarget, Combo, InputContext, InputMap, KeyCode, MouseButton, PadAxis, PadButton,
};
use xgc_store::{ProjectSession, StoreError};

const SOURCE_CHANGED: &str = "Source map changed. Review the current file before copying.";
pub(super) enum Outcome {
    Editing,
    Discard,
    Created(String),
}

pub(super) fn context_label(context: InputContext) -> &'static str {
    match context {
        InputContext::Always => "Always",
        InputContext::Gameplay => "Gameplay",
        InputContext::PausedMenu => "Paused Menu",
    }
}

fn label(target: &BindingTarget) -> String {
    match target {
        BindingTarget::Action(n) => format!("Action   {n}"),
        BindingTarget::Positive(n) => format!("Axis   {n} +"),
        BindingTarget::Negative(n) => format!("Axis   {n} −"),
    }
}

fn targets(map: &InputMap) -> impl Iterator<Item = BindingTarget> + '_ {
    map.actions
        .keys()
        .cloned()
        .map(BindingTarget::Action)
        .chain(map.axes.keys().flat_map(|n| {
            [
                BindingTarget::Positive(n.clone()),
                BindingTarget::Negative(n.clone()),
            ]
        }))
}

pub(super) struct MapDraft {
    pub(super) map: InputMap,
    source: Option<(String, InputMap)>,
    target: Option<BindingTarget>,
    file: String,
    name: String,
    binding: Binding,
    error: Option<&'static str>,
    discard: bool,
}

impl MapDraft {
    pub(super) fn new(map: InputMap, source: Option<String>) -> Self {
        let target = targets(&map).next();
        Self {
            source: source.map(|p| (p, map.clone())),
            map,
            target,
            file: String::new(),
            name: String::new(),
            binding: Binding::Key(KeyCode::Space),
            error: None,
            discard: false,
        }
    }

    fn add(&mut self, axis: bool) {
        let name = self.name.trim().to_owned();
        if name.is_empty() || name.chars().any(char::is_control) {
            self.error = Some("Enter an action or axis name.");
        } else if self.map.actions.contains_key(&name) || self.map.axes.contains_key(&name) {
            self.error = Some("That name is already used in this map.");
        } else {
            self.target = Some(if axis {
                self.map.axes.insert(name.clone(), Default::default());
                BindingTarget::Positive(name)
            } else {
                self.map.actions.insert(name.clone(), Vec::new());
                BindingTarget::Action(name)
            });
            self.name.clear();
            self.error = None;
        }
    }

    fn write(&self, project: &ProjectSession) -> Result<String, &'static str> {
        if !self.name.trim().is_empty() {
            return Err("Add the named action or axis, or clear the name.");
        }
        if let Some((path, base)) = &self.source {
            if read_input(project, path).as_ref() != Ok(base) {
                return Err(SOURCE_CHANGED);
            }
        }
        let text = self
            .map
            .to_ron()
            .map_err(|_| "Check the map bindings and try again.")?;
        project.create_input_file(&self.file,text.as_bytes()).map_err(|err|{
            if err.is_project_conflict() {"Project changed on disk. Reopen it before saving."}
            else if matches!(err,StoreError::Io(ref io) if io.kind()==std::io::ErrorKind::AlreadyExists) {
                "File already exists. Choose another name."
            }else if matches!(err,StoreError::Io(_)){
                "Could not create the file. Check write access."
            }else{"Use one file name without a folder or special characters."}
        })
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, project: &ProjectSession) -> Outcome {
        let mut outcome = Outcome::Editing;
        let mut create = false;
        ui.horizontal_wrapped(|ui| {
            if let Some((path, _)) = &self.source {
                ui.add(egui::Label::new(format!("Copy of {path}")).truncate())
                    .on_hover_text(path);
            } else {
                ui.strong("New Map");
            }
            if self.discard {
                ui.label("Discard all map edits?");
                if ui.button("Discard Changes").clicked() {
                    outcome = Outcome::Discard;
                }
                if ui.button("Keep Editing").clicked() {
                    self.discard = false;
                }
            } else if ui.button("Discard Map").clicked() {
                self.discard = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.file)
                    .hint_text("New file name")
                    .desired_width(156.),
            )
            .on_hover_text("Create a new .ron file in the project root");
            create = ui
                .add_enabled(
                    self.target.is_some() && !self.file.is_empty() && !self.discard,
                    egui::Button::new("Create Map File").fill(ACTIVE),
                )
                .clicked();
            if !self.file.is_empty() {
                ui.add(
                    egui::Label::new(format!(
                        "{}.ron",
                        self.file.strip_suffix(".ron").unwrap_or(&self.file)
                    ))
                    .truncate(),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text("Action or axis name")
                    .desired_width(156.),
            );
            if ui.button("Add Action").clicked() {
                self.add(false);
            }
            if ui.button("Add Axis").clicked() {
                self.add(true);
            }
        });
        if create {
            match self.write(project) {
                Ok(file) => return Outcome::Created(file),
                Err(message) => self.error = Some(message),
            }
        }
        if let Some(error) = self.error {
            ui.colored_label(GOLD, error);
            if error == SOURCE_CHANGED && ui.button("Keep Draft as New Map").clicked() {
                self.source = None;
                self.error = None;
            }
        }
        if self.target.is_some() {
            self.edit(ui);
        }
        outcome
    }

    fn edit(&mut self, ui: &mut Ui) {
        let mut target = self.target.clone().unwrap();
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("map-target")
                .width(158.)
                .truncate()
                .selected_text(label(&target))
                .show_ui(ui, |ui| {
                    for item in targets(&self.map) {
                        let title = label(&item);
                        ui.selectable_value(&mut target, item, title);
                    }
                });
            let name = target.name();
            let mut context = self.map.context(name);
            if self.map.actions.contains_key(name) && self.map.axes.contains_key(name) {
                ui.colored_label(GOLD, "Rename the duplicate action or axis in the source to set its context.");
            } else {
                ui.label("Active");
                egui::ComboBox::from_id_salt("input-context")
                    .width(118.)
                    .selected_text(context_label(context))
                    .show_ui(ui, |ui| {
                        for mode in [InputContext::Always, InputContext::Gameplay, InputContext::PausedMenu] {
                            ui.selectable_value(&mut context, mode, context_label(mode));
                        }
                    })
                    .response.on_hover_text("When this action or both axis directions are active. Paused Menu follows set_game_paused in game scripts. Editor Pause has no effect on this choice.");
                if self.map.context(name) != context {
                    if context == InputContext::Always {
                        self.map.contexts.remove(name);
                    } else {
                        self.map.contexts.insert(name.to_owned(), context);
                    }
                }
            }
        });
        // 右侧停靠时只剩约 440 点，设备与按键要成组换行，避免只露出按键文字。
        ui.horizontal_wrapped(|ui| {
            let analog = !matches!(target, BindingTarget::Action(_));
            if !analog && matches!(self.binding, Binding::Analog(_)) {
                self.binding = Binding::Pad(PadButton::South);
            }
            pick_input(ui, &mut self.binding, analog);
            if ui.button("Add Binding").clicked() {
                let list = target.bindings_mut(&mut self.map).unwrap();
                self.error = if list.contains(&self.binding) {
                    Some("Already bound to this input.")
                } else {
                    list.push(self.binding.clone());
                    None
                };
            }
        });
        self.target = Some(target.clone());
        let context = self.map.context(target.name());
        let other: Vec<_> = targets(&self.map)
            .filter(|other| other != &target && context.overlaps(self.map.context(other.name())))
            .collect();
        let current = target.bindings(&self.map).unwrap();
        if current.is_empty() {
            ui.colored_label(MUTED, "Unbound");
        }
        let mut remove = None;
        for (index, item) in current.iter().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button("Remove")
                        .on_hover_text("Remove this binding from the draft")
                        .clicked()
                    {
                        remove = Some(index);
                    }
                    ui.label(bindings(std::slice::from_ref(item)));
                    for alias in &other {
                        if alias
                            .bindings(&self.map)
                            .unwrap()
                            .iter()
                            .any(|b| b.overlaps(item))
                        {
                            ui.colored_label(GOLD, format!("Shared with {}", label(alias)));
                        }
                    }
                });
            });
        }
        if let Some(i) = remove {
            target.bindings_mut(&mut self.map).unwrap().remove(i);
            self.error = None;
        }
    }
}

fn pick_input(ui: &mut Ui, binding: &mut Binding, analog: bool) {
    let kind = match binding {
        Binding::Key(_) | Binding::Combo(_) => "Keyboard",
        Binding::Pad(_) => "Gamepad",
        Binding::Analog(_) => "Analog",
        Binding::Mouse(_) => "Mouse",
    };
    egui::ComboBox::from_id_salt("map-device")
        .width(99.)
        .selected_text(kind)
        .show_ui(ui, |ui| {
            for (label, initial) in [
                ("Keyboard", Binding::Key(KeyCode::Space)),
                ("Gamepad", Binding::Pad(PadButton::South)),
                ("Mouse", Binding::Mouse(MouseButton::Left)),
                ("Analog", Binding::Analog(PadAxis::LeftX)),
            ] {
                if label == "Analog" && !analog {
                    continue;
                }
                if ui.selectable_label(kind == label, label).clicked() && label != kind {
                    *binding = initial;
                }
            }
        });
    match binding {
        Binding::Key(_) | Binding::Combo(_) => {
            let mut combo = match binding {
                Binding::Combo(c) => c.clone(),
                Binding::Key(key) => Combo {
                    key: *key,
                    shift: false,
                    control: false,
                    alt: false,
                },
                _ => unreachable!(),
            };
            pick(ui, &mut combo.key, xgc_host::window::keyboard_codes());
            ui.checkbox(&mut combo.control, "Ctrl");
            ui.checkbox(&mut combo.alt, "Alt");
            ui.checkbox(&mut combo.shift, "Shift");
            *binding = combo.into();
        }
        Binding::Mouse(b) => pick(
            ui,
            b,
            [MouseButton::Left, MouseButton::Right, MouseButton::Middle],
        ),
        Binding::Pad(b) => pick(ui, b, PadButton::ALL.iter().copied()),
        Binding::Analog(a) => pick(ui, a, PadAxis::ALL.iter().copied()),
    }
}

fn pick<T: std::fmt::Debug + Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    options: impl IntoIterator<Item = T>,
) {
    egui::ComboBox::from_id_salt("map-binding")
        .width(115.)
        .truncate()
        .selected_text(format!("{current:?}"))
        .show_ui(ui, |ui| {
            for option in options {
                ui.selectable_value(current, option, format!("{option:?}"));
            }
        });
}
