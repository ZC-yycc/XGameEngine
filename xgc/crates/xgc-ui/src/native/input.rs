//! winit 事件立即交给对应树。松手在下一次主键按下前或事件批末提交。
use super::{surface::Screen, PhysicalPosition, PhysicalSize, State, WindowEvent, WindowKey};
use crate::{
    input::{ModifiersState, MouseButton, Stroke},
    layout::Pixels,
    WidgetId,
};
use winit::event::{ElementState, MouseScrollDelta, TouchPhase};

#[derive(Default)]
pub(super) struct Device {
    cursor: Option<[f32; 2]>,
    // 鼠标和触摸共用按键路由。只允许鼠标样本在再次入窗时复用。
    last_mouse: Option<[f32; 2]>,
    modifiers: ModifiersState,
    touch: Option<u64>,
    ime: Option<WidgetId>,
    area: Option<Pixels>,
}

impl Device {
    fn after_blur(&self) -> Self {
        // winit 在窗口重新激活后仍会合并同位置的移动。保留鼠标坐标用于下一次
        // 明确按下，离窗时仍须等 CursorEntered，不能把触摸当成鼠标恢复。
        Self {
            cursor: self
                .cursor
                .filter(|&p| self.touch.is_none() && Some(p) == self.last_mouse),
            last_mouse: self.last_mouse,
            ..Default::default()
        }
    }
}

impl Screen {
    pub(super) fn sync_ime(&mut self) {
        let field = self.tree.draft().and_then(|_| self.tree.focused());
        if self.device.ime != field {
            if self.device.ime.is_some() {
                self.window.set_ime_allowed(false);
            }
            if field.is_some() {
                self.window.set_ime_allowed(true);
            }
            self.device.ime = field;
            self.device.area = None;
        }
        if let Some(area) = self.tree.ime_area() {
            if self.device.area != Some(area) {
                let [x, y] = area.min;
                self.window.set_ime_cursor_area(
                    PhysicalPosition::new(x as i32, y as i32),
                    PhysicalSize::new(
                        area.max[0].saturating_sub(x).max(1),
                        area.max[1].saturating_sub(y).max(1),
                    ),
                );
                self.device.area = Some(area);
            }
        }
    }

    pub(super) fn interrupt(&mut self) {
        self.tree.window_focus(false);
        self.sync_ime();
        self.device = Device::default();
    }

    fn inside(&self, [x, y]: [f32; 2]) -> bool {
        let size = self.info.size;
        x >= 0. && y >= 0. && x < size.width as f32 && y < size.height as f32
    }

    fn local(&self, to: &Screen, point: [f32; 2]) -> Option<[f32; 2]> {
        let a = self.window.inner_position().ok()?;
        let b = to.window.inner_position().ok()?;
        Some([
            a.x as f32 - b.x as f32 + point[0],
            a.y as f32 - b.y as f32 + point[1],
        ])
    }
}

/// 只报告设备提供的物理位置与键位。客户区以外的坐标可能为空。
#[derive(Clone, Copy, Debug)]
pub enum ViewInput {
    Key(super::PhysicalKey, ModifiersState, bool, bool),
    Move(Option<[f32; 2]>),
    Button(MouseButton, bool, Option<[f32; 2]>),
    Wheel(MouseScrollDelta, Option<[f32; 2]>),
    Touch(u64, TouchPhase, [f32; 2]),
}

impl<M> State<M> {
    pub(super) fn view_input(&mut self, key: WindowKey, event: &WindowEvent) -> Option<ViewInput> {
        let device = &self.screens[&key].device;
        // 已经分配给控件的拖动（包括从另一窗拖来）和触摸绝不改派给视口。
        if device.touch.is_some() || self.capture().is_some() {
            return None;
        }
        Some(match event {
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                let winit::keyboard::PhysicalKey::Code(code) = event.physical_key else {
                    return None;
                };
                ViewInput::Key(
                    code,
                    device.modifiers,
                    event.state.is_pressed(),
                    event.repeat,
                )
            }
            WindowEvent::CursorMoved { position, .. } => {
                // 视口可独占平移，即使不派给控件树也要保留下次按键的位置。
                let point = Some([position.x as f32, position.y as f32]);
                let device = &mut self.screens.get_mut(&key).unwrap().device;
                device.last_mouse = point;
                device.cursor = point;
                ViewInput::Move(point)
            }
            WindowEvent::CursorLeft { .. } => ViewInput::Move(None),
            WindowEvent::CursorEntered { .. } => {
                ViewInput::Move(device.last_mouse.filter(|&p| self.screens[&key].inside(p)))
            }
            WindowEvent::MouseInput { state, button, .. } => {
                ViewInput::Button(*button, state.is_pressed(), device.cursor)
            }
            WindowEvent::MouseWheel { delta, .. } => ViewInput::Wheel(*delta, device.cursor),
            WindowEvent::Touch(t) => {
                ViewInput::Touch(t.id, t.phase, [t.location.x as f32, t.location.y as f32])
            }
            _ => return None,
        })
    }

    fn capture(&self) -> Option<WindowKey> {
        self.screens
            .iter()
            .find(|(_, s)| s.tree.keyboard().pointer_busy)
            .map(|(&id, _)| id)
    }

    // 只在离开原客户区后做桌面坐标换算。候选重叠时不猜测遮挡顺序。
    fn receiver(&self, key: WindowKey, point: [f32; 2]) -> Option<(WindowKey, [f32; 2])> {
        let from = &self.screens[&key];
        if from.inside(point) {
            return None;
        }
        let mut targets = self.screens.iter().filter_map(|(&id, s)| {
            if id == key || !s.info.drawable() {
                return None;
            }
            let local = from.local(s, point)?;
            s.inside(local).then_some((id, local))
        });
        let only = targets.next()?;
        targets.next().is_none().then_some(only)
    }

    pub(super) fn pair(&mut self, key: WindowKey, other: WindowKey) -> (&mut Screen, &mut Screen) {
        debug_assert_ne!(key, other);
        let mut range = self.screens.range_mut(key.min(other)..=key.max(other));
        let first = range.next().unwrap().1;
        let last = range.next_back().unwrap().1;
        if key < other {
            (first, last)
        } else {
            (last, first)
        }
    }

    fn button(&mut self, key: WindowKey, button: MouseButton, pressed: bool) -> bool {
        let origin = self.capture().unwrap_or(key);
        let cursor = self.screens[&key].device.cursor;
        let point = cursor.and_then(|p| {
            if origin == key {
                Some(p)
            } else {
                self.screens[&key].local(&self.screens[&origin], p)
            }
        });
        let Some(point) = point else {
            self.screens.get_mut(&origin).unwrap().tree.cancel_pointer();
            return true;
        };
        if pressed {
            return self
                .screens
                .get_mut(&origin)
                .unwrap()
                .tree
                .press(button, point);
        }
        let seconds = self.started_at.elapsed().as_secs_f64();
        if let Some((other, local)) = self.receiver(origin, point) {
            let (from, to) = self.pair(origin, other);
            return from
                .tree
                .release(button, point, seconds, Some((&to.tree, local)));
        }
        self.screens
            .get_mut(&origin)
            .unwrap()
            .tree
            .release(button, point, seconds, None)
    }

    fn motion(&mut self, key: WindowKey, point: [f32; 2]) -> bool {
        let owner = self.capture().unwrap_or(key);
        self.screens.get_mut(&key).unwrap().device.cursor = Some(point);
        let local = if owner == key {
            Some(point)
        } else {
            self.screens[&key].local(&self.screens[&owner], point)
        };
        let s = self.screens.get_mut(&owner).unwrap();
        let old = s.tree.hovered();
        let handled = s.tree.pointer_moved(local.unwrap_or([f32::NAN; 2]));
        if old != s.tree.hovered() || owner != key {
            s.redraw();
        }
        handled
    }

    pub(super) fn input(&mut self, key: WindowKey, event: &WindowEvent) -> bool {
        let screen = self.screens.get_mut(&key).unwrap();
        match event {
            WindowEvent::Focused(false) => {
                let active = screen.tree.focused().is_some()
                    || screen.tree.keyboard().pointer_busy
                    || screen.tree.popup().is_some();
                let mut device = screen.device.after_blur();
                device.cursor = device.cursor.filter(|&point| screen.inside(point));
                screen.interrupt();
                screen.device = device;
                if active {
                    screen.redraw();
                }
                false
            }
            WindowEvent::Focused(true) => {
                screen.tree.window_focus(true);
                false
            }
            WindowEvent::ModifiersChanged(m) => {
                screen.device.modifiers = m.state();
                false
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                if *is_synthetic {
                    return true;
                }
                let stroke = Stroke {
                    key: event.logical_key.clone(),
                    text: event.text.as_ref().map(ToString::to_string),
                    modifiers: screen.device.modifiers,
                    pressed: event.state.is_pressed(),
                    repeat: event.repeat,
                };
                screen.tree.key(stroke, &mut self.clipboard)
            }
            WindowEvent::Ime(ime) => screen.tree.ime(ime.clone()),
            WindowEvent::CursorMoved { position, .. } => {
                let point = [position.x as f32, position.y as f32];
                screen.device.last_mouse = Some(point);
                self.motion(key, point)
            }
            WindowEvent::CursorEntered { .. } => {
                // winit 会合并相同坐标的移动。离窗期间继续拒绝点击，入窗后仅恢复
                // 本窗最后一个有效点。位置变化时随后的移动会在按键前覆盖它。
                if screen.device.touch.is_none() {
                    screen.device.cursor = screen.device.last_mouse.filter(|&p| screen.inside(p));
                }
                false
            }
            WindowEvent::CursorLeft { .. } => {
                // 有捕获时系统也会报告移出。只保留已记录的窗外坐标。
                if screen.device.cursor.is_some_and(|p| screen.inside(p)) {
                    screen.device.cursor = None;
                }
                if screen.tree.hovered().is_some() {
                    screen.redraw();
                }
                screen.tree.update_hover(None);
                false
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.button(key, *button, *state == ElementState::Pressed)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let delta = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        [*x, *y].map(|n| n * 32. * screen.info.scale_factor as f32)
                    }
                    MouseScrollDelta::PixelDelta(p) => [p.x as f32, p.y as f32],
                };
                screen
                    .device
                    .cursor
                    .is_some_and(|p| screen.tree.wheel(p, delta))
            }
            WindowEvent::Touch(t) => {
                let point = [t.location.x as f32, t.location.y as f32];
                match t.phase {
                    TouchPhase::Started if screen.device.touch.is_none() => {
                        screen.device.touch = Some(t.id);
                        screen.device.cursor = Some(point);
                        self.button(key, MouseButton::Left, true)
                    }
                    _ if screen.device.touch != Some(t.id) => true,
                    TouchPhase::Moved => self.motion(key, point),
                    TouchPhase::Ended => {
                        screen.device.touch = None;
                        screen.device.cursor = Some(point);
                        self.button(key, MouseButton::Left, false)
                    }
                    TouchPhase::Cancelled | TouchPhase::Started => {
                        screen.device.touch = None;
                        screen.tree.cancel_pointer();
                        true
                    }
                }
            }
            _ => false,
        }
    }

    /// 原生事件循环可能在一次唤醒内送来两次完整手势。只在下一次有效主键按下
    /// 之前结算已经松开的那一次。交错按键、失焦、Esc 仍走原来的取消路径。
    pub(super) fn release_before_press(
        &self,
        device: &Device,
        event: &WindowEvent,
    ) -> Option<WindowKey> {
        let starts = match event {
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => device.cursor.is_some() && device.touch.is_none(),
            WindowEvent::Touch(t) => t.phase == TouchPhase::Started && device.touch.is_none(),
            _ => false,
        };
        if !starts {
            return None;
        }
        self.screens
            .iter()
            .find_map(|(&key, s)| s.tree.release_pending().then_some(key))
    }

    pub(super) fn finish_input(&mut self) -> Vec<WindowKey> {
        let owner = self.capture();
        for (&key, s) in &mut self.screens {
            if Some(key) != owner {
                s.tree.finish_input_batch(None);
            }
        }
        owner
            .map(|key| self.finish_gesture(key))
            .unwrap_or_default()
    }

    pub(super) fn finish_gesture(&mut self, key: WindowKey) -> Vec<WindowKey> {
        let mut changed = Vec::new();
        let dest = self.screens[&key].tree.drop_window().and_then(|root| {
            self.screens
                .iter()
                .find(|(_, s)| s.tree.root() == root)
                .map(|(&id, _)| id)
        });
        let released = if let Some(to) = dest {
            let (a, b) = self.pair(key, to);
            changed.push(to);
            a.tree.finish_input_batch(Some(&mut b.tree))
        } else {
            self.screens
                .get_mut(&key)
                .unwrap()
                .tree
                .finish_input_batch(None)
        };
        if released {
            changed.push(key);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_keeps_only_mouse_location_not_pressed_state() {
        let last = Some([120., 100.]);
        let mut d = Device {
            cursor: last,
            last_mouse: last,
            modifiers: ModifiersState::SHIFT,
            ..Default::default()
        };
        let resumed = d.after_blur();
        assert_eq!(resumed.cursor, last);
        assert!(resumed.modifiers.is_empty());
        d.cursor = None;
        assert_eq!(d.after_blur().cursor, None);
        assert_eq!(d.after_blur().last_mouse, last);
        d.touch = Some(8);
        d.cursor = last;
        assert_eq!(d.after_blur().cursor, None);
        assert_eq!(d.after_blur().touch, None);
        d.touch = None;
        d.cursor = Some([300., 400.]);
        assert_eq!(d.after_blur().cursor, None);
    }
}
