//! 触点以固定步为界。主触点独占左键，第二根手指不会接手第一次按下的按钮。
use super::*;
use std::collections::BTreeMap;
use xgc_script::TouchInput;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Start,
    Move,
    End,
    Cancel,
}
use TouchPhase::*;

#[derive(Default)]
pub(super) struct Contacts {
    points: BTreeMap<u64, Contact>,
    primary: Option<u64>,
}

struct Contact {
    position: [f32; 2],
    force: f32,
    phase: Option<TouchPhase>,
}

impl Contact {
    fn active(&self) -> bool {
        !matches!(self.phase, Some(End | Cancel))
    }
}

impl WindowInput {
    pub fn touching(&self) -> bool {
        self.contacts.points.values().any(Contact::active)
    }

    /// 只接管从可见视口内开始的触点。离开可交互区域等同于取消，不在边界处合成点击。
    pub fn touch(&mut self, id: u64, phase: TouchPhase, point: Option<[f32; 2]>, force: f32) {
        let [w, h] = self.resolution.unwrap_or(DEFAULT_UI_VIEWPORT);
        let point =
            point.filter(|&[x, y]| (0.0..w as f32).contains(&x) && (0.0..h as f32).contains(&y));
        let force = if force.is_finite() {
            force.clamp(0., 1.)
        } else {
            0.
        };
        if phase == Start {
            let Some(position) = point else {
                return;
            };
            if self.contacts.points.get(&id).is_some_and(Contact::active) {
                return;
            }
            if !self.touching() {
                self.pointer = None;
                // 触摸接管期间会屏蔽鼠标事件。先取消尚未结束的鼠标拖动，不能用新位置松开旧按钮。
                if self.pressed_mouse_in_viewport[MouseButton::Left as usize] {
                    self.button(MouseButton::Left, false);
                }
                self.contacts.primary = Some(id);
                self.move_to(point);
                self.button(MouseButton::Left, true);
            }
            self.contacts.points.insert(
                id,
                Contact {
                    position,
                    force,
                    phase: Some(Start),
                },
            );
            return;
        }
        let Some(contact) = self.contacts.points.get_mut(&id).filter(|p| p.active()) else {
            return;
        };
        let phase = if point.is_none() { Cancel } else { phase };
        contact.force = force;
        if let Some(pos) = point {
            contact.position = pos;
        }
        // 第一模拟步前的多次移动合并为最新位置，但仍能观察到开始。
        if !(phase == Move && contact.phase == Some(Start)) {
            contact.phase = Some(phase);
        }
        if self.contacts.primary == Some(id) {
            self.move_to(if phase == Cancel { None } else { point });
            if matches!(phase, Cancel | End) {
                self.button(MouseButton::Left, false);
                self.contacts.primary = None;
                self.pointer = None;
            }
        }
    }

    pub(super) fn cancel_touches(&mut self) {
        for point in self.contacts.points.values_mut().filter(|p| p.active()) {
            point.phase = Some(Cancel);
            point.force = 0.;
        }
        if self.contacts.primary.take().is_some() {
            self.pointer = None;
            self.primary_down = false;
            self.pointer_button(MouseButton::Left, false, None, false);
        }
    }

    pub(crate) fn take_touches(&mut self) -> Vec<TouchInput> {
        let mut touches = Vec::with_capacity(self.contacts.points.len());
        self.contacts.points.retain(|&id, contact| {
            let phase = match contact.phase {
                Some(Start) => "started",
                Some(Move) => "moved",
                Some(End) => "ended",
                Some(Cancel) => "cancelled",
                None => "stationary",
            };
            touches.push(TouchInput {
                id,
                position: contact.position,
                force: contact.force,
                phase: phase.into(),
            });
            let keep = contact.active();
            contact.phase = None;
            keep
        });
        touches
    }
}
