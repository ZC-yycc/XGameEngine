//! 试玩世界仅接受当前 Game 图像所属窗口的设备事件。控件手势优先。
use super::*;
use crate::{game_view::Placement, workspace::WindowId};
use xgc_host::window::WindowInput;
use xgc_sim::{KeyCode, MouseButton};
use xgc_ui::{
    input::{ModifiersState as Mods, MouseButton as Button, Shortcuts},
    native::{MouseScrollDelta, PhysicalKey as Key, TouchPhase, ViewInput},
};

#[derive(Default)]
pub(super) struct GameInput {
    pub device: WindowInput,
    pub owner: Option<WindowId>,
    touch: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Route {
    Pass,
    Consumed,
    Control(Control),
    Zoom,
}

impl Control {
    pub fn shortcut(self) -> Option<Mods> {
        Some(
            Mods::CONTROL
                | match self {
                    Self::PlayStop => Mods::empty(),
                    Self::PauseResume => Mods::SHIFT,
                    Self::Step => Mods::ALT,
                    Self::Mute => return None,
                },
        )
    }
}

impl GameInput {
    pub fn release(&mut self) {
        if self.owner.take().is_some() {
            self.touch = None;
            self.device.lose_focus();
        }
    }

    pub fn focus(&mut self, window: WindowId, tree: &mut Tree) -> bool {
        let keys = tree.keyboard();
        if keys.interrupted || keys.overlay || keys.pointer_busy || tree.focus(None).is_err() {
            return false;
        }
        if self.owner != Some(window) {
            self.release();
            self.owner = Some(window);
        }
        tree.set_game_focus(true);
        true
    }

    pub fn reconcile(&mut self, window: WindowId, tree: &mut Tree, visible: bool) {
        let owns = self.owner == Some(window);
        if owns && (!visible || tree.keyboard().shortcuts() != Shortcuts::Game) {
            self.release();
        }
        tree.set_game_focus(self.owner == Some(window));
    }

    fn modifiers(&self, mut mods: Mods) -> Mods {
        // 窗口可能先收到物理修饰键，后收到系统修饰状态。
        use KeyCode::*;
        let keys = &self.device.gameplay().keys;
        for (flag, left, right) in [
            (Mods::SHIFT, ShiftLeft, ShiftRight),
            (Mods::CONTROL, ControlLeft, ControlRight),
            (Mods::ALT, AltLeft, AltRight),
        ] {
            if keys.contains(&left) || keys.contains(&right) {
                mods.insert(flag);
            }
        }
        mods
    }

    fn key(&mut self, tree: &mut Tree, key: Key, mods: Mods, pressed: bool, repeat: bool) -> Route {
        if repeat {
            return Route::Consumed;
        }
        let mods = self.modifiers(mods);
        if pressed {
            if key == Key::Escape && mods.shift_key() {
                self.release();
                tree.set_game_focus(false);
                return Route::Consumed;
            }
            if key == Key::F11 && mods.is_empty() {
                self.device.lose_focus();
                self.touch = None;
                return Route::Zoom;
            }
            if key == Key::KeyP {
                if let Some(control) = [Control::PlayStop, Control::PauseResume, Control::Step]
                    .into_iter()
                    .find(|c| c.shortcut() == Some(mods))
                {
                    // 单步只在暂停后启用。运行中也不把禁用的快捷键发给游戏。
                    return if control == Control::Step {
                        Route::Consumed
                    } else {
                        Route::Control(control)
                    };
                }
            }
        }
        if let Some(code) = xgc_sim::physical_key!(Key, key) {
            self.device.key(code, pressed);
        }
        Route::Consumed
    }

    fn leave(&mut self, tree: &mut Tree) -> Route {
        self.release();
        tree.set_game_focus(false);
        Route::Pass
    }

    pub fn route(
        &mut self,
        window: WindowId,
        tree: &mut Tree,
        image: Option<&Placement>,
        event: ViewInput,
    ) -> Route {
        self.reconcile(window, tree, image.is_some());
        let Some(view) = image else {
            return Route::Pass;
        };
        let owns = self.owner == Some(window);
        match event {
            ViewInput::Key(key, mods, pressed, repeat) if owns => {
                self.key(tree, key, mods, pressed, repeat)
            }
            ViewInput::Move(point) if owns && self.touch.is_none() => {
                view.move_pointer(&mut self.device, point);
                Route::Pass
            }
            ViewInput::Button(button, down, point) => {
                if self.touch.is_some() {
                    return Route::Consumed;
                }
                if down && point.is_none_or(|p| view.pixel(p).is_none()) {
                    return self.leave(tree);
                }
                let button = match button {
                    Button::Left => MouseButton::Left,
                    Button::Right => MouseButton::Right,
                    Button::Middle => MouseButton::Middle,
                    _ => return Route::Pass,
                };
                if down {
                    if !self.focus(window, tree) {
                        return Route::Pass;
                    }
                } else if !owns || !self.device.gameplay().mouse.contains(&button) {
                    return Route::Pass;
                }
                view.move_pointer(&mut self.device, point);
                self.device.button(button, down);
                Route::Consumed
            }
            ViewInput::Wheel(delta, point)
                if owns
                    && self.touch.is_none()
                    && point.is_some_and(|p| view.pixel(p).is_some()) =>
            {
                view.move_pointer(&mut self.device, point);
                self.device.wheel(match delta {
                    MouseScrollDelta::LineDelta(x, y) => [x * 8., y * 8.],
                    MouseScrollDelta::PixelDelta(p) => [p.x as f32, p.y as f32],
                });
                Route::Consumed
            }
            ViewInput::Touch(id, phase, p) => {
                match (self.touch, phase) {
                    (None, TouchPhase::Started) => {
                        if view.pixel(p).is_none() {
                            return self.leave(tree);
                        }
                        if !self.device.gameplay().mouse.is_empty() {
                            return Route::Consumed;
                        }
                        if !self.focus(window, tree) {
                            return Route::Pass;
                        }
                        self.touch = Some(id);
                        view.move_pointer(&mut self.device, Some(p));
                        self.device.button(MouseButton::Left, true);
                    }
                    (None, _) => return Route::Pass,
                    (Some(active), _) if id != active || !owns => {}
                    (_, TouchPhase::Moved) => view.move_pointer(&mut self.device, Some(p)),
                    (_, TouchPhase::Ended) => {
                        view.move_pointer(&mut self.device, Some(p));
                        self.device.button(MouseButton::Left, false);
                        self.touch = None;
                        self.device.move_to(None);
                    }
                    (_, TouchPhase::Cancelled | TouchPhase::Started) => {
                        self.touch = None;
                        self.device.move_to(None);
                        self.device.button(MouseButton::Left, false);
                    }
                }
                Route::Consumed
            }
            _ => Route::Pass,
        }
    }
}

#[cfg(test)]
mod tests;
impl View<'_> {
    pub(super) fn sync_game(&mut self, windows: &mut Windows<'_, ()>, start: bool) {
        let game = self.workspace.primary(Kind::Game);
        let open = self.workspace.owner(game);
        let input = &mut self.doc.playback.input;
        let old = input.owner;
        if input.owner != open {
            input.release();
        }
        for id in self.workspace.windows() {
            let Some(key) = self.desktop.key(id) else {
                continue;
            };
            let Some(dock) = self.desktop.dock(id) else {
                continue;
            };
            let active = windows.info(key).is_some_and(|i| i.drawable())
                && windows.window(key).is_some_and(Window::has_focus);
            let Some(tree) = windows.tree(key) else {
                continue;
            };
            let visible = active
                && open == Some(id)
                && dock
                    .body(game)
                    .and_then(|b| tree.geometry(b))
                    .is_some_and(|g| !g.visible.size().contains(&0));
            if start && visible && !tree.keyboard().text {
                input.focus(id, tree);
            }
            input.reconcile(id, tree, visible);
        }
        if old != input.owner {
            if let Some(main) = self.desktop.key(MAIN) {
                windows.redraw(main);
            }
        }
    }

    pub(super) fn route(&mut self, key: WindowKey, tree: &mut Tree, event: ViewInput) -> bool {
        let Some(id) = self.desktop.id(key) else {
            return false;
        };
        let game = self.workspace.primary(Kind::Game);
        let canvas = self
            .desktop
            .dock(id)
            .and_then(|d| d.body(game))
            .and_then(|_| self.workspace.state(game).game.as_ref())
            .map(|tools| tools.canvas)
            .filter(|c| {
                tree.geometry(*c)
                    .is_some_and(|g| !g.visible.size().contains(&0))
            });
        if let Some(canvas) = canvas {
            if self.doc.game.navigate(tree, canvas, event) {
                self.doc.playback.input.release();
                tree.set_game_focus(false);
                self.focus_changed = true;
                return true;
            }
        }
        if !self.doc.state.is_playing() || self.doc.state.is_paused() {
            tree.set_game_focus(false);
            return false;
        }
        let image = canvas.and(self.doc.game.placement.as_ref());
        let before = self.doc.playback.input.owner;
        let routed = self.doc.playback.input.route(id, tree, image, event);
        if before != self.doc.playback.input.owner {
            self.bar.feedback = None;
            self.focus_changed = true;
        }
        match routed {
            Route::Control(action) => self.bar.enqueue(Command::Playback(action)),
            Route::Zoom => self.bar.enqueue(Command::ZoomGame),
            Route::Consumed => return true,
            Route::Pass => return false,
        }
        true
    }
}
