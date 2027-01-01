//! 只在目标或冒泡阶段取一次输入。批量应用时重新核对行编号，内联子项自主管理命令。
use super::{VirtualList, WidgetId, WidgetTree};
use crate::{
    input::{Action, Key, MouseButton, NamedKey, Phase, Reply, Role},
    layout::{Axis, Geometry, Part},
    Control,
};
use std::{cell::RefCell, hash::Hash, rc::Rc};

type Inbox = Rc<RefCell<Vec<Intent>>>;

pub(super) enum Intent {
    Wheel(f32),
    Track(f32),
    Begin(f32),
    Move(f32),
    End,
    Activate(WidgetId),
    Navigate(WidgetId, NamedKey),
}

pub(super) fn listen(tree: &mut WidgetTree, id: WidgetId, events: Inbox) -> Result<(), String> {
    tree.on_input(id, move |msg| {
        if msg.phase == Phase::Capture {
            return Reply::Pass;
        }
        let mut queue = events.borrow_mut();
        if let Action::Scroll([_, y]) = msg.action {
            if y.is_finite() && *y != 0. {
                queue.push(Intent::Wheel(*y));
                return Reply::Handled;
            }
        }
        if msg.phase == Phase::Target {
            match (msg.target.part, msg.action) {
                (
                    Part::Track(Axis::Vertical),
                    Action::Down {
                        point,
                        button: MouseButton::Left,
                    },
                ) => queue.push(Intent::Track(point[1])),
                (
                    Part::Thumb(Axis::Vertical),
                    Action::Down {
                        point,
                        button: MouseButton::Left,
                    },
                ) => queue.push(Intent::Begin(point[1])),
                (Part::Thumb(Axis::Vertical), Action::Move(point)) => {
                    queue.push(Intent::Move(point[1]))
                }
                (Part::Thumb(Axis::Vertical), Action::Up { point, .. }) => {
                    queue.push(Intent::Move(point[1]));
                    queue.push(Intent::End);
                }
                (_, Action::Cancel) => queue.push(Intent::End),
                _ => {}
            }
        }
        Reply::Pass
    })
}

pub(super) fn row(tree: &mut WidgetTree, id: WidgetId, events: Inbox) -> Result<(), String> {
    if tree.role(id) != Some(Role::Button) {
        return Ok(());
    }
    tree.on_input(id, move |msg| {
        use NamedKey::*;
        if msg.phase == Phase::Target && msg.target.part == Part::Body {
            match msg.action {
                Action::Activate { .. } => events.borrow_mut().push(Intent::Activate(id)),
                Action::Key(s) if s.pressed && s.modifiers.is_empty() => {
                    if let Key::Named(
                        key @ (ArrowUp | ArrowDown | Home | End | PageUp | PageDown),
                    ) = s.key
                    {
                        events.borrow_mut().push(Intent::Navigate(id, key));
                        return Reply::Handled;
                    }
                }
                _ => {}
            }
        }
        Reply::Pass
    })
}

impl<K: Copy + Eq + Hash, T: Control> VirtualList<K, T> {
    pub(super) fn input(
        &mut self,
        tree: &mut WidgetTree,
        g: Geometry,
        extent: f64,
        view: super::super::View,
        make: &mut impl FnMut(K) -> T,
    ) -> Result<(f64, Option<K>), String> {
        use NamedKey::*;
        let page = g.bounds.size()[1];
        let height = view.theme.control_height;
        let range = (extent - page).max(0.);
        let mut offset = g.offset[1].min(range);
        let mut focus = None;
        let mut events = std::mem::take(&mut *self.events.borrow_mut());
        for event in events.drain(..) {
            match event {
                Intent::Wheel(delta) => offset -= delta as f64 / view.scale,
                Intent::Track(y) => {
                    if let Some(bar) = g.bars[1] {
                        offset += if y < bar.thumb.min[1] as f32 {
                            -page
                        } else {
                            page
                        };
                    }
                }
                Intent::Begin(y) => self.drag = Some((y, offset)),
                Intent::End => self.drag = None,
                Intent::Move(y) => {
                    if let Some((start, base)) = self.drag {
                        offset =
                            super::super::drag_offset(base, (y - start) as f64, page, range, view);
                    }
                }
                Intent::Activate(id) | Intent::Navigate(id, _) => {
                    let Some(&(key, _)) = self.active.iter().find(|(_, row)| *row == id) else {
                        continue;
                    };
                    let Some(&index) = self.positions.get(&key) else {
                        continue;
                    };
                    if let Intent::Navigate(_, key) = event {
                        if tree.focused() != Some(id) || tree.draft().is_some() {
                            continue;
                        }
                        let last = self.order.len() - 1;
                        let step = ((page / height).floor() as usize).max(1);
                        let start = focus.map_or(index, |k| self.positions[&k]);
                        let next = match key {
                            ArrowUp => start.saturating_sub(1),
                            ArrowDown => (start + 1).min(last),
                            PageUp => start.saturating_sub(step),
                            PageDown => start.saturating_add(step).min(last),
                            Home => 0,
                            End => last,
                            _ => continue,
                        };
                        let forward = matches!(key, ArrowDown | PageDown | Home);
                        let mut candidate = Some(next);
                        let mut target = None;
                        while let Some(i) = candidate {
                            let k = self.order[i];
                            let enabled = if let Some(row) = self.row(k) {
                                tree.get::<T>(row).is_some_and(crate::Control::interactive)
                                    && tree.role(row) == Some(Role::Button)
                            } else {
                                make(k).interactive()
                            };
                            if enabled {
                                target = Some(i);
                                break;
                            }
                            candidate = if forward {
                                (i < last).then_some(i + 1)
                            } else {
                                i.checked_sub(1)
                            };
                        }
                        let Some(next) = target else { continue };
                        focus = Some(self.order[next]);
                        let top = next as f64 * height;
                        offset = offset.min(top).max(top + height - page);
                    } else {
                        focus = None;
                        self.select(tree, Some(key))?;
                    }
                }
            }
            offset = offset.clamp(0., range);
        }
        *self.events.borrow_mut() = events;
        Ok((offset, focus))
    }
}
