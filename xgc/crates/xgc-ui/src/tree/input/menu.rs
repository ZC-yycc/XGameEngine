//! 菜单与下拉框共用弹层作用域，物理行边界同时供绘制和命中查询。
use super::{body, Action, Key, NamedKey, Stroke, WidgetId, WidgetTree};
use crate::{
    layout::{Damage, Pixels},
    Choice,
};
use xgc_reflect::Value;

#[derive(Clone, Copy, Debug)]
pub struct MenuLayout {
    pub owner: WidgetId,
    pub bounds: Pixels,
    pub active: usize,
    pub first: usize,
    pub count: usize,
    height: u32,
}
impl MenuLayout {
    pub fn row(&self, i: usize) -> Option<Pixels> {
        if i < self.first || i >= self.first + self.count {
            return None;
        }
        let mut p = self.bounds;
        p.min[1] += (i - self.first) as u32 * self.height;
        p.max[1] = p.min[1] + self.height;
        Some(p)
    }
    pub(crate) fn item(&self, p: [u32; 2]) -> Option<usize> {
        self.bounds
            .contains(p)
            .then(|| self.first + ((p[1] - self.bounds.min[1]) / self.height) as usize)
    }
}
impl WidgetTree {
    pub fn menu_layout(&self) -> Option<MenuLayout> {
        let popup = self.input.popup?;
        let choice = self.get::<Choice>(popup.root)?;
        let len = choice.items.len();
        if len == 0 {
            return None;
        }
        let (size, scale, theme) = self.view_metrics()?;
        let anchor = self.geometry(popup.root)?.visible;
        if size.contains(&0) || anchor.size().contains(&0) {
            return None;
        }
        let height = ((theme.control_height * scale).round() as u32).clamp(1, size[1]);
        let below = size[1] - anchor.max[1];
        let above = anchor.min[1];
        let down = below >= above || below / height >= len as u32;
        let room = if down { below } else { above };
        let count = len.min((room / height).max(1) as usize);
        let active = popup.current.min(len - 1);
        let first = popup
            .first
            .min(active)
            .max((active + 1).saturating_sub(count))
            .min(len - count);
        let width = anchor.size()[0]
            .max((theme.number_width * 2. * scale) as u32)
            .min(size[0]);
        let x = anchor.min[0].min(size[0] - width);
        let total = height * count as u32;
        let y = if down {
            anchor.max[1].min(size[1] - total)
        } else {
            above.saturating_sub(total)
        };
        Some(MenuLayout {
            owner: popup.root,
            active,
            first,
            count,
            height,
            bounds: Pixels {
                min: [x, y],
                max: [x + width, y + total],
            },
        })
    }
    pub(super) fn toggle_menu(&mut self, id: WidgetId) {
        if self.popup() == Some(id) {
            self.close_popup();
            return;
        }
        if self.open_popup(id).is_ok() && self.menu_layout().is_none() {
            self.close_popup();
        }
    }
    pub(super) fn choose(&mut self, id: WidgetId, i: usize) {
        if self.popup() != Some(id) {
            return;
        }
        let Some(choice) = self.get::<Choice>(id) else {
            return;
        };
        if i >= choice.items.len() {
            return;
        }
        let commands = choice.commands;
        self.close_popup();
        if !commands {
            self.control_value(id, "choice.index", Value::I64(i as i64));
        }
        self.send(body(id), Action::Choose(i));
    }

    fn move_menu(&mut self, menu: MenuLayout, delta: isize) {
        let last = self.get::<Choice>(menu.owner).unwrap().items.len() - 1;
        let active = menu.active.saturating_add_signed(delta).min(last);
        let p = self.input.popup.as_mut().unwrap();
        p.current = active;
        p.first = menu
            .first
            .min(active)
            .max((active + 1).saturating_sub(menu.count));
        self.queue(menu.owner, Damage::PAINT);
        self.refresh_hover();
    }

    pub(super) fn menu_wheel(&mut self, y: f32) -> bool {
        if let Some(menu) = self.menu_layout() {
            if y.is_finite() && y != 0. {
                self.move_menu(menu, if y > 0. { -1 } else { 1 });
            }
            return true;
        }
        false
    }
    pub(super) fn menu_key(&mut self, stroke: &Stroke) -> bool {
        use NamedKey::*;
        let Some(menu) = self.menu_layout() else {
            return false;
        };
        match stroke.key {
            Key::Named(ArrowDown) => self.move_menu(menu, 1),
            Key::Named(ArrowUp) => self.move_menu(menu, -1),
            Key::Named(Home) => self.move_menu(menu, isize::MIN),
            Key::Named(End) => self.move_menu(menu, isize::MAX),
            Key::Named(Enter | Space) if !stroke.repeat => self.choose(menu.owner, menu.active),
            Key::Named(Tab | Escape) if !stroke.repeat => {
                self.close_popup();
            }
            _ => {}
        }
        true
    }
}
