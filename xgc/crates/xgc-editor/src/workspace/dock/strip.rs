use super::{controls::width, *};
use xgc_ui::input::{Key, ModifiersState, NamedKey, Shortcuts, Stroke};

impl Group {
    fn show_range(&mut self, t: &mut Tree, mut at: usize) -> Result<(), String> {
        let mut budget = self.budget;
        self.first = at;
        for (i, ((_, widget), &desired)) in self.tabs.iter().zip(&self.widths).enumerate() {
            let value = if i == at && (i == self.first || desired <= budget) {
                at += 1;
                let value = desired.min(budget);
                budget -= value;
                value
            } else {
                0.
            };
            width(t, *widget, value)?;
        }
        self.end = at;
        Ok(())
    }

    fn center_active(&mut self, t: &mut Tree) -> Result<(), String> {
        let mut first = self
            .tabs
            .iter()
            .position(|&(p, _)| p == self.active)
            .unwrap();
        let mut remaining = self.budget - self.widths[first];
        while first > 0 && remaining >= self.widths[first - 1] {
            first -= 1;
            remaining -= self.widths[first];
        }
        self.show_range(t, first)
    }
}

impl Dock {
    pub(super) fn header(
        &mut self,
        t: &mut Tree,
        i: usize,
        room: f64,
        px: f64,
        measure: &mut Measure<'_>,
    ) -> Result<(), String> {
        let g = &mut self.groups[i];
        let count = g.tabs.len();
        let base = (room - 4. - 84.).max(0.);
        g.widths = g
            .tabs
            .iter()
            .map(|(id, _)| measure(&id.title(), px)[0] + 24.)
            .collect();
        let overflow = count > 1 && g.widths.iter().sum::<f64>() > base;
        let step = if overflow { 24. } else { 0. };
        for arrow in g.arrows {
            width(t, arrow, step)?;
        }
        g.budget = (base - 2. * step).max(0.);
        g.center_active(t)
    }

    pub(super) fn adjacent(&self, active: Id, next: bool) -> Option<Id> {
        let g = self.groups.iter().find(|g| g.active == active)?;
        let at = g.tabs.iter().position(|(id, _)| *id == active)?;
        let len = g.tabs.len();
        Some(
            g.tabs[if next {
                (at + 1) % len
            } else {
                (at + len - 1) % len
            }]
            .0,
        )
    }

    /// 用同一应用时钟驱动拖过箭头时的翻页。只移显示范围，源身份和活动项保持不变。
    /// 返回 true 时，调用方要继续安排重绘。
    pub fn scroll_drag(&mut self, t: &mut Tree, now: f64) -> Result<bool, String> {
        let Some((_, point)) = *self.pointer.borrow() else {
            self.scrolling = None;
            return Ok(false);
        };
        if !now.is_finite() {
            return Err("Invalid frame time.".into());
        }
        for g in &mut self.groups {
            for (dir, &arrow) in g.arrows.iter().enumerate() {
                if !t
                    .geometry(arrow)
                    .is_some_and(|r| r.visible.contains(point.map(|x| x as u32)))
                {
                    continue;
                }
                if (dir == 0 && g.first == 0) || (dir == 1 && g.end == g.tabs.len()) {
                    self.scrolling = None;
                    return Ok(false);
                }
                if let Some((old, then)) = self.scrolling {
                    if old == arrow && now >= then {
                        if now - then >= 0.32 {
                            let at = if dir == 1 { g.first + 1 } else { g.first - 1 };
                            g.show_range(t, at)?;
                            self.scrolling = Some((arrow, now));
                            self.scrolled = true;
                        }
                        return Ok(true);
                    }
                }
                self.scrolling = Some((arrow, now));
                return Ok(true);
            }
        }
        self.scrolling = None;
        Ok(false)
    }

    pub(super) fn finish_scroll(&mut self, t: &mut Tree) -> Result<(), String> {
        if self.pointer.borrow().is_none() {
            self.scrolling = None;
            if self.scrolled {
                for g in &mut self.groups {
                    g.center_active(t)?;
                }
                self.scrolled = false;
            }
        }
        Ok(())
    }

    /// 仅处理控件树未消费的键。命令使用指针实际所在的组，不能穿透输入框、弹层或游戏。
    pub fn shortcut(&self, t: &Tree, key: &Stroke) -> bool {
        if !key.pressed || key.repeat || t.keyboard().shortcuts() != Shortcuts::Editor {
            return false;
        }
        if self.zoomed && key.key == Key::Named(NamedKey::Escape) && key.modifiers.is_empty() {
            self.events
                .borrow_mut()
                .push(Command::Zoom(self.groups[0].active));
            return true;
        }
        let Some(mut id) = t.hovered().map(|h| h.widget) else {
            return false;
        };
        let group = loop {
            if let Some(group) = self.groups.iter().find(|g| g.frame == id) {
                break group;
            }
            let Ok(Some(parent)) = t.parent(id) else {
                return false;
            };
            id = parent;
        };
        let command = match (&key.key, key.modifiers) {
            (Key::Named(NamedKey::Space), m) if m == ModifiersState::SHIFT => {
                Command::Zoom(group.active)
            }
            (Key::Named(NamedKey::PageDown | NamedKey::PageUp), m)
                if m == ModifiersState::CONTROL && group.tabs.len() > 1 =>
            {
                Command::Page(group.active, key.key == Key::Named(NamedKey::PageDown))
            }
            _ => return false,
        };
        self.events.borrow_mut().push(command);
        true
    }
}
