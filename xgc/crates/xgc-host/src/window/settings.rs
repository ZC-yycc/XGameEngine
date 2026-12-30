//! 玩家设置草稿与提交逻辑只供游戏内 UI 使用。
use crate::{
    preferences::{binding_label, ControllerButton, Override},
    Preferences, ScriptedRunner,
};
use std::collections::BTreeMap;
use xgc_sim::{Binding, BindingTarget, Combo, InputMap, PadAxis, PadButton};
pub mod words;
use words::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputDevice {
    Keyboard,
    Controller,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveChoice {
    Retry,
    Discard,
    CancelQuit,
}

#[derive(Default)]
pub struct SettingsMenu {
    original: Option<InputMap>,
    draft: Option<Draft>,
}

struct Draft {
    values: Preferences,
    failed: bool,
}

impl SettingsMenu {
    pub fn new(runner: &ScriptedRunner, input: &mut Option<InputMap>) -> Self {
        let menu = Self {
            original: input.clone(),
            draft: None,
        };
        if let Some(map) = input {
            runner.preferences().apply_bindings(map);
        }
        menu
    }

    pub fn open(&mut self, runner: &mut ScriptedRunner) {
        if self.draft.is_some() {
            return;
        }
        runner.clear_input();
        self.draft = Some(Draft {
            values: runner.preferences().clone(),
            failed: false,
        });
    }

    pub fn is_open(&self) -> bool {
        self.draft.is_some()
    }

    pub fn values(&self) -> Option<&Preferences> {
        self.draft.as_ref().map(|d| &d.values)
    }

    pub fn edit(&mut self) -> Option<&mut Preferences> {
        self.draft.as_mut().map(|d| &mut d.values)
    }

    pub fn failed(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.failed)
    }

    pub fn cancel(&mut self) {
        self.draft = None;
    }

    pub fn apply(&mut self, runner: &mut ScriptedRunner, input: &mut Option<InputMap>) -> bool {
        let Some(draft) = &mut self.draft else {
            return false;
        };
        if let Err(err) = runner.save_preferences(draft.values.clone()) {
            eprintln!("写入 settings.json 失败：{err}");
            draft.failed = true;
            return false;
        }
        *input = self.original.clone();
        if let Some(map) = input {
            runner.preferences().apply_bindings(map);
            runner.refresh_text_bindings(map);
        }
        self.draft = None;
        true
    }

    pub fn has_bindings(&self) -> bool {
        self.original
            .as_ref()
            .is_some_and(|m| !m.actions.is_empty() || !m.axes.is_empty())
    }

    pub fn bindings(&self, device: InputDevice) -> Vec<BindingRow> {
        match (&self.draft, &self.original) {
            (Some(d), Some(m)) => d.binding_table(m, device),
            _ => Vec::new(),
        }
    }

    pub fn rebind(&mut self, row: usize, key: Option<Combo>) {
        self.change(InputDevice::Keyboard, row, key, |v| &mut v.bindings);
    }

    pub fn rebind_button(&mut self, row: usize, button: Option<PadButton>) {
        self.change(
            InputDevice::Controller,
            row,
            button.map(|key| ControllerButton { key }),
            |v| &mut v.buttons,
        );
    }

    fn change<T>(
        &mut self,
        device: InputDevice,
        row: usize,
        key: Option<T>,
        select: impl FnOnce(&mut Preferences) -> &mut Vec<Override<T>>,
    ) {
        let Some(target) = self.bindings(device).into_iter().nth(row).map(|r| r.target) else {
            return;
        };
        if let Some(values) = self.edit() {
            let items = select(values);
            items.retain(|b| b.target != target);
            if let Some(key) = key {
                items.push(Override {
                    target,
                    binding: key,
                });
            }
        }
    }

    pub fn reset_bindings(&mut self, device: InputDevice) {
        if let Some(values) = self.edit() {
            match device {
                InputDevice::Keyboard => values.bindings.clear(),
                InputDevice::Controller => values.buttons.clear(),
            }
        }
    }
}

pub struct BindingRow {
    target: BindingTarget,
    pub name: String,
    label: String,
    pub others: Vec<String>,
    pub shared: bool,
    pub changed: bool,
}

impl BindingRow {
    pub fn label(&self) -> &str {
        &self.label
    }
}

fn button_label(button: PadButton) -> &'static str {
    use PadButton::*;
    match button {
        South => "A",
        East => "B",
        West => "X",
        North => "Y",
        LeftBumper => "LB",
        RightBumper => "RB",
        LeftTrigger => "LT",
        RightTrigger => "RT",
        LeftStick => "L3",
        RightStick => "R3",
        Start => "Start",
        Select => "Back",
        DpadUp => "D-pad Up",
        DpadDown => "D-pad Down",
        DpadLeft => "D-pad Left",
        DpadRight => "D-pad Right",
    }
}

impl Draft {
    fn binding_table(&self, original: &InputMap, device: InputDevice) -> Vec<BindingRow> {
        let lang = self.values.language;
        let mut map = original.clone();
        self.values.apply_bindings(&mut map);
        let mut rows = Vec::new();
        // 一个动作的备用键仍能实际触发，不能只看主键，也不能与自身冲突。
        let mut users: BTreeMap<usize, Vec<(usize, Binding)>> = BTreeMap::new();
        let mut row = |target, name: String, bindings: &[Binding]| {
            let mut primary = None;
            let mut others = Vec::new();
            for binding in bindings {
                // 冲突按物理输入判断。左右 Shift 等显示名相同的键仍是两个不同的键。
                let (id, label) = match (device, binding) {
                    (InputDevice::Keyboard, Binding::Key(code)) => {
                        (*code as usize, Some(binding_label(binding)))
                    }
                    (InputDevice::Keyboard, Binding::Combo(c)) => {
                        (c.key as usize, Some(binding_label(binding)))
                    }
                    (InputDevice::Controller, Binding::Pad(b)) => {
                        (*b as usize, Some(button_label(*b).to_owned()))
                    }
                    (InputDevice::Controller, Binding::Analog(PadAxis::LeftTrigger)) => {
                        (PadButton::LeftTrigger as usize, None)
                    }
                    (InputDevice::Controller, Binding::Analog(PadAxis::RightTrigger)) => {
                        (PadButton::RightTrigger as usize, None)
                    }
                    _ => {
                        others.push(binding_label(binding));
                        continue;
                    }
                };
                users
                    .entry(id)
                    .or_default()
                    .push((rows.len(), binding.clone()));
                let Some(label) = label else {
                    others.push(binding_label(binding));
                    continue;
                };
                if primary.is_none() {
                    primary = Some(label);
                } else {
                    others.push(label);
                }
            }
            let changed = match device {
                InputDevice::Keyboard => self.values.bindings.iter().any(|b| b.target == target),
                InputDevice::Controller => self.values.buttons.iter().any(|b| b.target == target),
            };
            rows.push(BindingRow {
                target,
                name,
                label: primary.unwrap_or_else(|| "—".to_owned()),
                others,
                shared: false,
                changed,
            });
        };
        for (name, bindings) in &map.actions {
            row(
                BindingTarget::Action(name.clone()),
                control(lang, name).to_owned(),
                bindings,
            );
        }
        for (name, axis) in &map.axes {
            row(
                BindingTarget::Negative(name.clone()),
                format!("{}  −", control(lang, name)),
                &axis.negative,
            );
            row(
                BindingTarget::Positive(name.clone()),
                format!("{}  +", control(lang, name)),
                &axis.positive,
            );
        }
        for group in users.values().filter(|v| v.len() > 1) {
            for (row, binding) in group {
                let context = map.context(rows[*row].target.name());
                let shared = group.iter().any(|(other, b)| {
                    row != other
                        && binding.overlaps(b)
                        && context.overlaps(map.context(rows[*other].target.name()))
                });
                rows[*row].shared |= shared;
            }
        }
        rows
    }
}
