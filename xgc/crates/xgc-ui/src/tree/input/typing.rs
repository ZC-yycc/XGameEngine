//! 单行草稿只存在于编辑会话，预编辑内容不进入原文或剪贴板。
use super::{body, Action, Ime, Role, WidgetId, WidgetTree};
use crate::layout::{Damage, Pixels};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub trait Clipboard {
    fn read(&mut self) -> Result<String, String>;
    fn write(&mut self, text: &str) -> Result<(), String>;
}

#[derive(Default)]
pub struct DesktopClipboard(Option<arboard::Clipboard>);
impl DesktopClipboard {
    fn open(&mut self) -> Result<&mut arboard::Clipboard, String> {
        if self.0.is_none() {
            self.0 = Some(
                arboard::Clipboard::new().map_err(|_| "Cannot open the clipboard. Try again.")?,
            );
        }
        Ok(self.0.as_mut().unwrap())
    }
}
impl Clipboard for DesktopClipboard {
    fn read(&mut self) -> Result<String, String> {
        self.open()?
            .get_text()
            .map_err(|_| "Cannot paste. Copy text and try again.".into())
    }
    fn write(&mut self, text: &str) -> Result<(), String> {
        self.open()?
            .set_text(text)
            .map_err(|_| "Cannot copy text. Try again.".into())
    }
}

pub struct Draft {
    line: Option<(std::rc::Rc<crate::text::TextLayout>, [f32; 2])>,
    error: Option<String>,
    text: String,
    anchor: usize,
    cursor: usize,
    restore: Option<WidgetId>,
    pub(super) armed: bool,
    preedit: Option<(String, Option<(usize, usize)>)>,
    pub(super) area: Option<Pixels>,
}

impl Draft {
    pub(super) fn suspend(&mut self) {
        self.line = None;
        self.preedit = None;
        self.area = None;
        self.armed = false;
        self.restore = None;
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }
    pub fn preedit(&self) -> Option<(&str, Option<(usize, usize)>)> {
        self.preedit.as_ref().map(|(s, c)| (s.as_str(), *c))
    }
    pub fn composing(&self) -> bool {
        self.preedit.is_some()
    }

    fn boundary(&self, n: usize) -> bool {
        n == self.text.len() || self.text.grapheme_indices(true).any(|(i, _)| i == n)
    }

    pub(super) fn replace(&mut self, value: &str) {
        self.line = None;
        self.error = None;
        let range = self.selection();
        let end = range.start + value.len();
        self.text.replace_range(range, value);
        // 删除选区或插入组合符也可能让两侧合成一个新字素。
        self.cursor = self
            .text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|&i| i >= end)
            .unwrap_or(self.text.len());
        self.anchor = self.cursor;
    }
    pub(super) fn motion(&mut self, right: bool, extend: bool, edge: bool) {
        let selected = self.selection();
        self.cursor = if edge {
            if right {
                self.text.len()
            } else {
                0
            }
        } else if !extend && !selected.is_empty() {
            if right {
                selected.end
            } else {
                selected.start
            }
        } else if right {
            self.text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .find(|&i| i > self.cursor)
                .unwrap_or(self.text.len())
        } else {
            self.text[..self.cursor]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i)
        };
        if !extend {
            self.anchor = self.cursor;
        }
    }
    pub(super) fn erase(&mut self, right: bool) {
        if self.selection().is_empty() {
            self.motion(right, true, false);
        }
        self.replace("");
    }
    pub(super) fn transfer(
        &mut self,
        command: &str,
        clipboard: &mut dyn Clipboard,
    ) -> Result<(), String> {
        match command {
            "a" => {
                self.anchor = 0;
                self.cursor = self.text.len();
            }
            "v" => {
                let s = clipboard.read()?;
                if s.chars().any(char::is_control) {
                    return Err("Paste a single line of text.".into());
                }
                if !s.is_empty() {
                    self.replace(&s);
                }
            }
            "c" | "x" if !self.selection().is_empty() => {
                clipboard.write(&self.text[self.selection()])?;
                if command == "x" {
                    self.replace("");
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl WidgetTree {
    pub(in crate::tree) fn field_layout(
        &mut self,
        layout: std::rc::Rc<crate::text::TextLayout>,
        origin: [f32; 2],
        area: Pixels,
    ) {
        if let Some(d) = self.input.draft.as_mut() {
            d.area = Some(area);
            d.line = (!d.composing()).then_some((layout, origin));
        }
    }
    pub(super) fn point_field(&mut self, id: WidgetId, point: [f32; 2], extend: bool) {
        if self.focused() != Some(id) {
            return;
        }
        let Some(d) = self.draft().filter(|d| !d.composing()) else {
            return;
        };
        let Some((layout, origin)) = &d.line else {
            return;
        };
        let Some(hit) = layout.hit([point[0] - origin[0], point[1] - origin[1]]) else {
            return;
        };
        let anchor = if extend { d.anchor } else { hit.byte };
        let _ = self.select_text(anchor, hit.byte);
    }
    pub fn draft(&self) -> Option<&Draft> {
        self.input.draft.as_ref()
    }

    /// 初值取自实际属性。提交只发一次意图，写入和撤销由调用方处理。
    pub fn begin_edit(&mut self, id: WidgetId, text: String) -> Result<(), String> {
        if self.role(id) != Some(Role::Text)
            || text.chars().any(char::is_control)
            || self.draft().is_some()
        {
            return Err("Start editing a single available text field.".into());
        }
        let restore = self.focused().filter(|&old| old != id);
        self.focus(Some(id))?;
        self.input.draft = Some(Draft {
            line: None,
            error: None,
            text,
            anchor: 0,
            cursor: 0,
            restore,
            armed: false,
            preedit: None,
            area: None,
        });
        let d = self.input.draft.as_mut().unwrap();
        d.cursor = d.text.len();
        self.queue(id, Damage::PAINT);
        Ok(())
    }

    pub fn select_text(&mut self, anchor: usize, cursor: usize) -> Result<(), String> {
        let d = self
            .input
            .draft
            .as_mut()
            .ok_or("No text field is being edited.")?;
        if d.composing() || !d.boundary(anchor) || !d.boundary(cursor) {
            return Err("Select complete characters outside IME composition.".into());
        }
        d.cursor = cursor;
        d.anchor = anchor;
        self.queue(self.focused().unwrap(), Damage::PAINT);
        Ok(())
    }
    /// 候选窗跟随文字实际光标。调用方传窗口内的物理像素。
    pub fn set_ime_area(&mut self, area: Pixels) {
        if let Some(d) = self.input.draft.as_mut() {
            d.area = Some(area);
        }
    }
    pub fn ime_area(&self) -> Option<Pixels> {
        let d = self.draft()?;
        d.area
            .or_else(|| self.geometry(self.focused()?).map(|g| g.visible))
    }
    pub(super) fn finish_edit(&mut self, submit: bool, restore: bool) -> bool {
        let Some(mut d) = self.input.draft.take() else {
            return false;
        };
        let id = self.focused().unwrap();
        self.queue(id, Damage::PAINT);
        if submit {
            if let Err(message) = self.update_field(id, &d.text) {
                d.error = Some(message);
                d.anchor = 0;
                d.cursor = d.text.len();
                self.input.draft = Some(d);
                return false;
            }
        }
        self.send(
            body(id),
            if submit {
                Action::Submit(d.text)
            } else {
                Action::Cancel
            },
        );
        if restore
            && (d.restore.is_some()
                || (self.get::<crate::NumberBox>(id).is_none()
                    && self.get::<crate::TextBox>(id).is_none()))
        {
            self.set_focus(d.restore.filter(|&target| self.focusable(target)));
        }
        true
    }

    pub fn ime(&mut self, event: Ime) -> bool {
        let Some(id) = self.focused() else {
            return false;
        };
        let Some(d) = self.input.draft.as_mut() else {
            return false;
        };
        match event {
            Ime::Enabled => d.armed = true,
            Ime::Disabled => {
                d.preedit = None;
                d.armed = false;
            }
            // 空预编辑常紧挨提交。在收到提交或禁用之前，快捷键保持关闭。
            Ime::Preedit(s, c) if d.armed => {
                let cursor = c.filter(|&(a, b)| s.is_char_boundary(a) && s.is_char_boundary(b));
                d.preedit = Some((s, cursor));
            }
            Ime::Commit(s) if d.armed => {
                d.preedit = None;
                if !s.is_empty() && !s.chars().any(char::is_control) {
                    d.replace(&s);
                    self.send(body(id), Action::Edited);
                }
            }
            _ => return true,
        }
        self.queue(id, Damage::PAINT);
        true
    }
}
