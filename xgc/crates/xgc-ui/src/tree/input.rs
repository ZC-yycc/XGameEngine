//! 每窗一棵树。焦点、草稿、菜单和捕获都绑定带代次的控件编号。
//! 处理器只分发意图。结构变更在分发结束后执行，不在遍历途中改写父链。
use super::{WidgetId, WidgetTree};
use crate::layout::{Damage, Hit, Part};

mod branch;
mod fields;
mod keys;
mod menu;
pub use menu::MenuLayout;
mod pointer;
mod policy;
mod typing;
pub use keys::Stroke;
pub use policy::{ButtonChange, Clicks, Drag, Keyboard, Shortcuts};
pub use typing::{Clipboard, DesktopClipboard, Draft};
pub use winit::{
    event::{Ime, MouseButton},
    keyboard::{Key, ModifiersState, NamedKey},
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    #[default]
    Group,
    Button,
    Text,
    Surface,
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub role: Role,
    /// 可见文字不足以表达操作时，必须提供完整名称。
    pub name: String,
    pub draggable: bool,
    pub accepts_drop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Capture,
    Target,
    Bubble,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Pass,
    Handled,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Focus(bool),
    Key(Stroke),
    Activate {
        double: bool,
    },
    Down {
        button: MouseButton,
        point: [f32; 2],
    },
    Move([f32; 2]),
    Up {
        button: MouseButton,
        point: [f32; 2],
    },
    DragStart,
    Drop {
        source: WidgetId,
        point: [f32; 2],
    },
    DragEnd {
        accepted: bool,
    },
    Scroll([f32; 2]),
    Cancel,
    Dismiss,
    Choose(usize),
    Edited,
    Submit(String),
    ClipboardError(String),
}

#[derive(Debug)]
pub struct Routed<'a> {
    pub current: WidgetId,
    pub target: Hit,
    pub phase: Phase,
    pub action: &'a Action,
}
type Handler = Box<dyn FnMut(&Routed<'_>) -> Reply>;

#[derive(Default)]
pub(super) struct Hooks {
    pub binding: Binding,
    handlers: Vec<Handler>,
}

#[derive(Clone, Copy)]
struct Popup {
    current: usize,
    first: usize,
    root: WidgetId,
    restore: Option<WidgetId>,
}
#[derive(Default)]
pub(super) struct State {
    focus: Option<WidgetId>,
    popup: Option<Popup>,
    draft: Option<Draft>,
    inactive: branch::Inactive,
    capture: Option<pointer::Press>,
    clicks: Clicks<Hit>,
    shortcuts: Vec<(Key, ModifiersState, WidgetId)>,
    paused: bool,
    interrupted: bool,
    game: bool,
}

fn body(widget: WidgetId) -> Hit {
    Hit {
        widget,
        part: Part::Body,
    }
}

impl WidgetTree {
    fn binding(&self, id: WidgetId) -> Option<&Binding> {
        self.node(id).ok()?.hooks.as_ref().map(|h| &h.binding)
    }

    pub fn role(&self, id: WidgetId) -> Option<Role> {
        let n = self.node(id).ok()?;
        Some(
            n.hooks
                .as_ref()
                .map_or_else(|| n.properties.role(), |h| h.binding.role),
        )
    }

    pub fn accessible_name(&self, id: WidgetId) -> Option<&str> {
        let n = self.node(id).ok()?;
        let name = self
            .binding(id)
            .map(|b| b.name.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| n.properties.accessible_name());
        (!name.trim().is_empty()).then_some(name)
    }

    pub fn bind(&mut self, id: WidgetId, binding: Binding) -> Result<(), String> {
        let n = self.node(id)?;
        if binding.role != Role::Group
            && binding.name.trim().is_empty()
            && n.properties.accessible_name().trim().is_empty()
        {
            return Err("Give the control an accessible name.".into());
        }
        if self.binding(id) == Some(&binding) {
            return Ok(());
        }
        self.release_input(id);
        if binding.role != Role::Button {
            self.input.shortcuts.retain(|&(_, _, target)| target != id);
        }
        self.node_mut(id)?
            .hooks
            .get_or_insert_with(Default::default)
            .binding = binding;
        self.queue(id, Damage::PAINT);
        Ok(())
    }

    pub fn on_input(
        &mut self,
        id: WidgetId,
        f: impl FnMut(&Routed<'_>) -> Reply + 'static,
    ) -> Result<(), String> {
        let node = self.node_mut(id)?;
        let role = node.properties.role();
        node.hooks
            .get_or_insert_with(|| {
                Box::new(Hooks {
                    binding: Binding {
                        role,
                        ..Default::default()
                    },
                    ..Default::default()
                })
            })
            .handlers
            .push(Box::new(f));
        Ok(())
    }

    fn within(&self, root: WidgetId, mut id: WidgetId) -> bool {
        loop {
            if id == root {
                return true;
            }
            let Ok(Some(parent)) = self.parent(id) else {
                return false;
            };
            id = parent;
        }
    }

    fn scope(&self) -> WidgetId {
        self.input.popup.map_or(self.root, |p| p.root)
    }

    fn available(&self, mut id: WidgetId) -> bool {
        let mut found = false;
        while let Ok(n) = self.node(id) {
            if !n.properties.interactive() || self.input.inactive.branches.contains(&id) {
                return false;
            }
            found |= id == self.scope();
            let Some(parent) = n.parent else { return found };
            id = parent;
        }
        false
    }

    fn send(&mut self, target: Hit, action: Action) -> bool {
        let mut path = Vec::new();
        let mut edge = target.widget;
        while edge != self.scope() {
            let Ok(Some(parent)) = self.parent(edge) else {
                return false;
            };
            path.push(parent);
            edge = parent;
        }
        let steps = path
            .iter()
            .rev()
            .map(|&id| (id, Phase::Capture))
            .chain([(target.widget, Phase::Target)])
            .chain(path.iter().map(|&id| (id, Phase::Bubble)));
        for (current, phase) in steps {
            let Ok(node) = self.node_mut(current) else {
                return false;
            };
            if let Some(h) = &mut node.hooks {
                let msg = Routed {
                    current,
                    target,
                    phase,
                    action: &action,
                };
                for handler in &mut h.handlers {
                    if handler(&msg) == Reply::Handled {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn focused(&self) -> Option<WidgetId> {
        self.input.focus
    }
    pub fn popup(&self) -> Option<WidgetId> {
        self.input.popup.map(|p| p.root)
    }

    fn focusable(&self, id: WidgetId) -> bool {
        matches!(
            self.role(id),
            Some(Role::Text | Role::Button | Role::Surface)
        ) && self.available(id)
    }
    pub fn focus(&mut self, id: Option<WidgetId>) -> Result<(), String> {
        if self.input.paused || id.is_some_and(|id| !self.focusable(id)) {
            return Err("This control cannot receive focus.".into());
        }
        self.set_focus(id);
        Ok(())
    }
    fn set_focus(&mut self, next: Option<WidgetId>) {
        if next == self.input.focus {
            return;
        }
        if let Some(old) = self.input.focus.take() {
            if self.input.draft.take().is_some() {
                self.send(body(old), Action::Cancel);
            }
            self.queue(old, Damage::PAINT);
            self.send(body(old), Action::Focus(false));
        }
        self.input.focus = next;
        if let Some(id) = next {
            self.input.draft = self.input.inactive.drafts.remove(&id);
            self.queue(id, Damage::PAINT);
            self.send(body(id), Action::Focus(true));
        }
    }

    /// 顺序与当前树的子项顺序一致，跳过被禁用或已裁掉的子树。
    pub fn focus_next(&mut self, reverse: bool) {
        if self.input.paused {
            return;
        }
        let mut order = Vec::new();
        let mut stack = vec![self.scope()];
        while let Some(id) = stack.pop() {
            let Ok(n) = self.node(id) else { continue };
            if !n.properties.interactive()
                || self.input.inactive.branches.contains(&id)
                || self.geometry(id).is_none_or(|g| {
                    g.visible
                        .min
                        .iter()
                        .zip(g.visible.max)
                        .any(|(&a, b)| a >= b)
                })
            {
                continue;
            }
            if self.role(id) != Some(Role::Group) {
                order.push(id);
            }
            stack.extend(n.children.iter().rev().copied());
        }
        if reverse {
            order.reverse();
        }
        let current = order.iter().position(|&id| Some(id) == self.input.focus);
        let next = current
            .and_then(|i| order.get(i + 1))
            .or(order.first())
            .copied();
        self.set_focus(next);
    }

    pub fn open_popup(&mut self, root: WidgetId) -> Result<(), String> {
        if self.input.paused || self.popup().is_some() || !self.available(root) || root == self.root
        {
            return Err("Close the current menu before opening another one.".into());
        }
        self.cancel_pointer();
        let restore = self.focused();
        self.set_focus(None);
        let current = self
            .get::<crate::Choice>(root)
            .map_or(0, |v| v.index as usize);
        self.input.popup = Some(Popup {
            root,
            restore,
            current,
            first: 0,
        });
        self.refresh_hover();
        self.focus_next(false);
        Ok(())
    }
    pub fn close_popup(&mut self) -> bool {
        let Some(menu) = self.input.popup else {
            return false;
        };
        self.cancel_pointer();
        self.set_focus(None);
        self.send(body(menu.root), Action::Dismiss);
        self.input.popup = None;
        self.refresh_hover();
        if !self.input.paused {
            self.set_focus(menu.restore.filter(|&id| self.focusable(id)));
        }
        true
    }

    pub fn window_focus(&mut self, active: bool) {
        self.input.paused = !active;
        if !active {
            self.input.game = false;
            self.input.interrupted = true;
            self.cancel_pointer();
            self.close_popup();
            self.set_focus(None);
            self.update_hover(None);
        }
    }

    pub fn set_game_focus(&mut self, game: bool) {
        self.input.game = game;
    }
    pub fn keyboard(&self) -> Keyboard {
        Keyboard {
            interrupted: self.input.paused || self.input.interrupted,
            pointer_busy: self.input.capture.is_some(),
            overlay: self.input.popup.is_some(),
            game: self.input.game,
            text: self.input.draft.is_some()
                || self
                    .focused()
                    .is_some_and(|id| self.role(id) == Some(Role::Text)),
        }
    }

    pub(crate) fn cancel_pointer_in(&mut self, root: WidgetId) {
        if self
            .input
            .capture
            .is_some_and(|p| self.within(root, p.hit.widget))
        {
            self.cancel_pointer();
        }
    }

    pub(super) fn release_input(&mut self, root: WidgetId) {
        self.cancel_pointer_in(root);
        if self.input.popup.is_some_and(|p| self.within(root, p.root)) {
            self.close_popup();
        }
        if self
            .input
            .popup
            .and_then(|p| p.restore)
            .is_some_and(|id| self.within(root, id))
        {
            self.input.popup.as_mut().unwrap().restore = None;
        }
        if self.focused().is_some_and(|id| self.within(root, id)) {
            self.set_focus(None);
        }
        // 容器切换正文时，标题等其他子树的连击仍属于同一目标。
        if self
            .input
            .clicks
            .latest_matches(|h| self.within(root, h.widget))
        {
            self.input.clicks = Clicks::default();
        }
    }

    pub(super) fn refresh_input(&mut self, id: WidgetId) {
        if self.popup() == Some(id) && self.get::<crate::Choice>(id).is_some() {
            self.close_popup();
        }
        if !self.node(id).unwrap().properties.interactive() {
            self.release_input(id);
        }
        if self
            .input
            .capture
            .is_some_and(|p| !self.available(p.hit.widget))
        {
            self.cancel_pointer();
        }
        if self.focused().is_some_and(|f| !self.available(f)) {
            self.set_focus(None);
        }
    }
    pub(super) fn remove_commands(&mut self, root: WidgetId) {
        let mut commands = std::mem::take(&mut self.input.shortcuts);
        commands.retain(|&(_, _, id)| !self.within(root, id));
        self.input.shortcuts = commands;
    }
}
