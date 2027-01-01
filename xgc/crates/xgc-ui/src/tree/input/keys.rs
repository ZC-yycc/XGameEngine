use super::{
    body, Action, Clipboard, Key, ModifiersState, NamedKey, Role, Shortcuts, WidgetId, WidgetTree,
};
use crate::layout::Damage;

/// 字符来自系统的文本事件，不从物理键推断用户输入的字形。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub key: Key,
    pub modifiers: ModifiersState,
    pub text: Option<String>,
    pub pressed: bool,
    pub repeat: bool,
}

fn normalize(key: &Key) -> Key {
    match key {
        Key::Character(s) if s.is_ascii() => Key::Character(s.to_ascii_lowercase().into()),
        _ => key.clone(),
    }
}

impl WidgetTree {
    /// 键盘和鼠标都激活同一个命令控件。冲突显式失败。
    pub fn shortcut(&mut self, id: WidgetId, key: Key, mods: ModifiersState) -> Result<(), String> {
        if self.role(id) != Some(Role::Button) {
            return Err("Choose a command button.".into());
        }
        let key = normalize(&key);
        if self
            .input
            .shortcuts
            .iter()
            .any(|(k, m, _)| k == &key && *m == mods)
        {
            return Err("This shortcut already has a command.".into());
        }
        self.input.shortcuts.push((key, mods, id));
        Ok(())
    }

    pub fn key(&mut self, stroke: Stroke, clipboard: &mut dyn Clipboard) -> bool {
        use NamedKey::*;
        let esc = stroke.key == Key::Named(Escape);
        if self.input.paused || self.input.interrupted {
            return true;
        }
        if self.input.capture.is_some() {
            if stroke.pressed && esc {
                self.cancel_pointer();
            }
            return true;
        }
        if self.draft().is_some_and(|d| d.composing()) {
            // 不把候选选择的 Enter、Esc、方向键或组合键交给应用。
            return true;
        }
        let owner = self.keyboard().shortcuts();
        if owner == Shortcuts::Game {
            return false;
        }
        let target = self.focused().unwrap_or(self.scope());
        if self.send(body(target), Action::Key(stroke.clone())) {
            return true;
        }
        if !stroke.pressed {
            return owner == Shortcuts::Blocked;
        }
        let command = if cfg!(target_os = "macos") {
            ModifiersState::SUPER
        } else {
            ModifiersState::CONTROL
        };
        let mods = stroke.modifiers;
        let plain = mods.is_empty();
        let shift = mods == ModifiersState::SHIFT;
        let tab = stroke.key == Key::Named(Tab) && (plain || shift);
        if self.menu_key(&stroke) {
            return true;
        }
        if self.draft().is_none() {
            if self.field_key(target, &stroke) {
                return true;
            }
            self.type_to_edit(target, &stroke);
        }
        if self.draft().is_some() {
            if tab {
                if !stroke.repeat && self.finish_edit(true, false) {
                    self.focus_next(shift);
                }
            } else if esc || stroke.key == Key::Named(Enter) {
                if !stroke.repeat {
                    self.finish_edit(!esc, true);
                }
            } else {
                self.edit_key(target, stroke, clipboard, mods == command);
            }
            return true;
        }
        if esc && self.popup().is_some() {
            if !stroke.repeat {
                self.close_popup();
            }
            return true;
        }
        if tab {
            self.focus_next(shift);
            return true;
        }
        if plain
            && matches!(stroke.key, Key::Named(Enter | Space))
            && self.role(target) == Some(Role::Button)
        {
            if !stroke.repeat {
                self.activate(body(target), false);
            }
            return true;
        }
        if owner == Shortcuts::Blocked {
            return true;
        }
        let key = normalize(&stroke.key);
        if let Some(&(_, _, id)) = self
            .input
            .shortcuts
            .iter()
            .find(|(k, m, _)| *m == mods && *k == key)
        {
            if !stroke.repeat && self.available(id) {
                self.activate(body(id), false);
            }
            return true;
        }
        false
    }

    fn edit_key(
        &mut self,
        id: WidgetId,
        stroke: Stroke,
        clipboard: &mut dyn Clipboard,
        command: bool,
    ) {
        use NamedKey::*;
        let draft = self.input.draft.as_mut().unwrap();
        let mods = stroke.modifiers;
        let shift = mods.shift_key();
        let before = draft.text().to_owned();
        if let Key::Character(s) = &stroke.key {
            if command && !stroke.repeat {
                if let Err(msg) = draft.transfer(&s.to_ascii_lowercase(), clipboard) {
                    self.send(body(id), Action::ClipboardError(msg));
                    return;
                }
            }
        }
        if mods.is_empty() || mods == ModifiersState::SHIFT {
            match stroke.key {
                Key::Named(ArrowLeft | ArrowRight | Home | End) => draft.motion(
                    matches!(stroke.key, Key::Named(ArrowRight | End)),
                    shift,
                    matches!(stroke.key, Key::Named(Home | End)),
                ),
                Key::Named(Backspace | Delete) => draft.erase(stroke.key == Key::Named(Delete)),
                _ => {}
            }
        }
        // 允许键盘布局用 AltGr 产生文本，但绝不把控制字符当成普通输入。
        if !mods.super_key() && (!mods.control_key() || mods.alt_key()) {
            if let Some(text) = stroke
                .text
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
            {
                draft.replace(&text);
            }
        }
        if draft.text() != before {
            self.send(body(id), Action::Edited);
        }
        self.queue(id, Damage::PAINT);
    }
}
