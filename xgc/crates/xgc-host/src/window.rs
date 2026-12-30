//! 窗口输入和逻辑视口。两个宿主在同一个固定步边界消费设备边沿。

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2};
use xgc_sim::{InputEdge, InputState, KeyCode, MouseButton, DEFAULT_UI_VIEWPORT};
use xgc_world::{HostUiInput, UiPointerEdge};
mod settings;
pub use settings::{
    save_prompt,
    words::{player_status, saved_label, settings_title, settings_warning, waiting_label},
    SaveChoice, SettingsMenu,
};

/// 编辑器和播放器先用 egui 的西文与符号，再用系统字体，最后补齐随包字形。
pub fn install_fonts(ctx: &egui::Context) {
    install_window_fonts(
        ctx,
        [
            ("system-cjk", xgc_render::load_system_cjk_font()),
            ("system-kr", xgc_render::load_system_korean_font()),
        ],
    );
}

fn install_window_fonts(
    ctx: &egui::Context,
    system: impl IntoIterator<Item = (&'static str, Option<Vec<u8>>)>,
) {
    let mut fonts = egui::FontDefinitions::default();
    let available = system
        .into_iter()
        .filter_map(|(name, bytes)| bytes.map(|data| (name, egui::FontData::from_owned(data))));
    let fallback = (
        "xgc-ui",
        egui::FontData::from_static(xgc_render::UI_FALLBACK),
    );
    for (name, data) in available.chain([fallback]) {
        fonts.font_data.insert(name.to_owned(), data.into());
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push(name.to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

const KEY_CODES: &[(Key, KeyCode)] = &[
    (Key::ArrowUp, KeyCode::ArrowUp),
    (Key::ArrowDown, KeyCode::ArrowDown),
    (Key::ArrowLeft, KeyCode::ArrowLeft),
    (Key::ArrowRight, KeyCode::ArrowRight),
    (Key::Escape, KeyCode::Escape),
    (Key::Tab, KeyCode::Tab),
    (Key::Backspace, KeyCode::Backspace),
    (Key::Enter, KeyCode::Enter),
    (Key::Space, KeyCode::Space),
    (Key::Delete, KeyCode::Delete),
    (Key::Num0, KeyCode::Digit0),
    (Key::Num1, KeyCode::Digit1),
    (Key::Num2, KeyCode::Digit2),
    (Key::Num3, KeyCode::Digit3),
    (Key::Num4, KeyCode::Digit4),
    (Key::Num5, KeyCode::Digit5),
    (Key::Num6, KeyCode::Digit6),
    (Key::Num7, KeyCode::Digit7),
    (Key::Num8, KeyCode::Digit8),
    (Key::Num9, KeyCode::Digit9),
    (Key::A, KeyCode::KeyA),
    (Key::B, KeyCode::KeyB),
    (Key::C, KeyCode::KeyC),
    (Key::D, KeyCode::KeyD),
    (Key::E, KeyCode::KeyE),
    (Key::F, KeyCode::KeyF),
    (Key::G, KeyCode::KeyG),
    (Key::H, KeyCode::KeyH),
    (Key::I, KeyCode::KeyI),
    (Key::J, KeyCode::KeyJ),
    (Key::K, KeyCode::KeyK),
    (Key::L, KeyCode::KeyL),
    (Key::M, KeyCode::KeyM),
    (Key::N, KeyCode::KeyN),
    (Key::O, KeyCode::KeyO),
    (Key::P, KeyCode::KeyP),
    (Key::Q, KeyCode::KeyQ),
    (Key::R, KeyCode::KeyR),
    (Key::S, KeyCode::KeyS),
    (Key::T, KeyCode::KeyT),
    (Key::U, KeyCode::KeyU),
    (Key::V, KeyCode::KeyV),
    (Key::W, KeyCode::KeyW),
    (Key::X, KeyCode::KeyX),
    (Key::Y, KeyCode::KeyY),
    (Key::Z, KeyCode::KeyZ),
    (Key::F1, KeyCode::F1),
    (Key::F2, KeyCode::F2),
    (Key::F3, KeyCode::F3),
    (Key::F4, KeyCode::F4),
    (Key::F5, KeyCode::F5),
    (Key::F6, KeyCode::F6),
    (Key::F7, KeyCode::F7),
    (Key::F8, KeyCode::F8),
    (Key::F9, KeyCode::F9),
    (Key::F10, KeyCode::F10),
    (Key::F11, KeyCode::F11),
    (Key::F12, KeyCode::F12),
];

const MOUSE_BUTTONS: &[(PointerButton, MouseButton)] = &[
    (PointerButton::Primary, MouseButton::Left),
    (PointerButton::Secondary, MouseButton::Right),
    (PointerButton::Middle, MouseButton::Middle),
];

fn modifiers(keys: Modifiers) -> [bool; 3] {
    [keys.shift, keys.ctrl, keys.alt]
}

pub fn fit_viewport(available: Rect, size: [u32; 2]) -> Option<Rect> {
    let size = Vec2::new(size[0] as f32, size[1] as f32);
    let scale = (available.width() / size.x).min(available.height() / size.y);
    (scale > 0.0 && scale.is_finite() && size.x > 0.0 && size.y > 0.0)
        .then(|| Rect::from_center_size(available.center(), size * scale))
}

fn logical_point(
    viewport: Rect,
    point: Pos2,
    size: [u32; 2],
    clip: Option<Rect>,
) -> Option<[f32; 2]> {
    if clip.is_some_and(|r| !r.contains(point)) {
        return None;
    }
    let offset = point - viewport.min;
    viewport.contains(point).then_some([
        offset.x * size[0] as f32 / viewport.width(),
        offset.y * size[1] as f32 / viewport.height(),
    ])
}

#[derive(Default)]
pub struct WindowInput {
    resolution: Option<[u32; 2]>,
    clip: Option<Rect>,
    blocked_keys: Vec<Key>,
    gameplay: InputState,
    gameplay_edges: Vec<InputEdge>,
    pressed_mouse_in_viewport: [bool; MOUSE_BUTTONS.len()],
    pointer: Option<[f32; 2]>,
    /// 脚本 `mouse_pos` 在光标移出视口后仍返回最后一次视口内的坐标。
    script_pos: [f32; 2],
    pointer_delta: [f32; 2],
    scroll: [f32; 2],
    primary_down: bool,
    cancel_pointer: bool,
    pointer_edges: Vec<UiPointerEdge>,
    navigation: Option<&'static str>,
    confirm: bool,
}

impl WindowInput {
    /// 坐标按完整图像换算。像素检视时，裁去的区域包括其他窗口，不能再接收 HUD 和游戏输入。
    pub fn set_display(&mut self, size: [u32; 2], clip: Option<Rect>) {
        self.clip = clip;
        let next = (size != DEFAULT_UI_VIEWPORT).then_some(size);
        if self.resolution != next {
            self.resolution = next;
            self.pointer = None;
            self.discard_ui_edges();
        }
    }

    /// 工作窗口失焦时清空捕获，已按住的键只发一次松开。
    /// 返回游戏不能把在搜索框里按住的键当作新的按下。
    pub fn release(&mut self, ctx: &egui::Context) {
        self.blocked_keys.clear();
        ctx.input(|i| self.blocked_keys.extend(i.keys_down.iter().copied()));
        let previous = std::mem::take(&mut self.gameplay);
        self.gameplay
            .append_edges_since(&previous, &mut self.gameplay_edges);
        self.pressed_mouse_in_viewport.fill(false);
        self.pointer = None;
        self.primary_down = false;
        self.pointer_delta = [0.; 2];
        self.scroll = [0.; 2];
        self.discard_ui_edges();
    }

    pub fn sample(&mut self, ctx: &egui::Context, viewport: Option<Rect>) {
        ctx.input(|input| {
            if !input.focused
                || input
                    .events
                    .iter()
                    .any(|event| matches!(event, Event::WindowFocused(false)))
            {
                self.gameplay.keys.clear();
                self.gameplay.mouse.clear();
                self.pointer = None;
                self.pointer_delta = [0.0; 2];
                self.scroll = [0.0; 2];
                self.discard_edges();
                self.primary_down = false;
                return;
            }
            self.blocked_keys.retain(|key| input.key_down(*key));
            let next_pointer = input.pointer.hover_pos().and_then(|pos| {
                logical_point(
                    viewport?,
                    pos,
                    self.resolution.unwrap_or(DEFAULT_UI_VIEWPORT),
                    self.clip,
                )
            });
            if viewport.is_some() {
                if let (Some(previous), Some(current)) = (self.pointer, next_pointer) {
                    self.pointer_delta[0] += current[0] - previous[0];
                    self.pointer_delta[1] += current[1] - previous[1];
                }
                if next_pointer.is_some() {
                    let wheel = input.raw_scroll_delta;
                    self.scroll[0] += wheel.x;
                    self.scroll[1] += wheel.y;
                }
            } else {
                self.pointer_delta = [0.0; 2];
                self.scroll = [0.0; 2];
            }
            self.pointer = next_pointer;
            if let Some(position) = self.pointer {
                self.script_pos = position;
            }
            self.primary_down = input.pointer.button_down(PointerButton::Primary);
            if viewport.is_none() {
                self.discard_ui_edges();
            }
            // egui 只报告组合键状态，输入映射用左侧键代表这一组修饰键。
            let held_modifiers = modifiers(input.modifiers);
            for (code, pressed) in [KeyCode::ShiftLeft, KeyCode::ControlLeft, KeyCode::AltLeft]
                .into_iter()
                .zip(held_modifiers)
            {
                if self.gameplay.keys.contains(&code) != pressed {
                    self.gameplay_edges.push(InputEdge::Key {
                        code,
                        pressed,
                        modifiers: held_modifiers,
                    });
                    self.set_key(code, pressed);
                }
            }
            for &(button, code) in MOUSE_BUTTONS {
                if self.pointer.is_some() && input.pointer.button_down(button) {
                    self.gameplay.mouse.insert(code);
                } else {
                    self.gameplay.mouse.remove(&code);
                }
            }
            for event in &input.events {
                match *event {
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        ..
                    } => {
                        self.record_pointer(viewport, pos, button, pressed);
                    }
                    Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        modifiers,
                        ..
                    } => {
                        self.blocked_keys.retain(|k| *k != key);
                        self.record_key(key, pressed, modifiers, viewport.is_some());
                    }
                    _ => {}
                }
            }
            for &(key, code) in KEY_CODES {
                self.set_key(
                    code,
                    input.key_down(key) && !self.blocked_keys.contains(&key),
                );
            }
        });
    }

    fn record_pointer(
        &mut self,
        viewport: Option<Rect>,
        pos: Pos2,
        button: PointerButton,
        pressed: bool,
    ) {
        let point = viewport.and_then(|viewport| {
            logical_point(
                viewport,
                pos,
                self.resolution.unwrap_or(DEFAULT_UI_VIEWPORT),
                self.clip,
            )
        });
        if button == PointerButton::Primary && viewport.is_some() {
            self.pointer_edges.push(if pressed {
                UiPointerEdge::Press(point)
            } else {
                UiPointerEdge::Release(point)
            });
        }
        let Some(index) = MOUSE_BUTTONS.iter().position(|&(key, _)| key == button) else {
            return;
        };
        // 在视口内开始的点击允许在外部释放，类似 HUD 的捕获边界。
        if pressed && point.is_none() {
            return;
        }
        let active = &mut self.pressed_mouse_in_viewport[index];
        if *active != pressed {
            *active = pressed;
            self.gameplay_edges.push(InputEdge::Mouse {
                button: MOUSE_BUTTONS[index].1,
                pressed,
            });
        }
    }

    /// 回放使用真实窗口的按键映射，包括同一步的短按和 HUD 确认。
    pub fn replay_key(&mut self, key: Key, pressed: bool) {
        self.record_key(key, pressed, Modifiers::NONE, true);
    }

    pub fn supports_replay_key(key: Key) -> bool {
        KEY_CODES.iter().any(|&(supported, _)| supported == key)
    }

    fn record_key(&mut self, key: Key, pressed: bool, mods: Modifiers, has_viewport: bool) {
        if let Some(&(_, code)) = KEY_CODES.iter().find(|&&(candidate, _)| key == candidate) {
            if self.gameplay.keys.contains(&code) != pressed {
                self.set_key(code, pressed);
                self.gameplay_edges.push(InputEdge::Key {
                    code,
                    pressed,
                    modifiers: modifiers(mods),
                });
            }
        }
        if pressed && has_viewport && !mods.command && !mods.alt {
            match key {
                Key::Tab => self.navigation = Some("tab"),
                Key::ArrowUp => self.navigation = Some("up"),
                Key::ArrowDown => self.navigation = Some("down"),
                Key::ArrowLeft => self.navigation = Some("left"),
                Key::ArrowRight => self.navigation = Some("right"),
                Key::Enter | Key::Space => self.confirm = true,
                _ => {}
            }
        }
    }

    fn set_key(&mut self, code: KeyCode, pressed: bool) {
        if pressed {
            self.gameplay.keys.insert(code);
        } else {
            self.gameplay.keys.remove(&code);
        }
    }

    pub fn gameplay(&self) -> &InputState {
        &self.gameplay
    }

    pub(crate) fn gameplay_edges(&self) -> &[InputEdge] {
        &self.gameplay_edges
    }

    pub(crate) fn discard_gameplay_edges(&mut self) {
        self.gameplay_edges.clear();
    }

    /// 取走自上一个固定步以来累计的指针位置 / 位移 / 滚轮；位移与滚轮只消费一次。
    pub(crate) fn take_script_pointer(&mut self) -> ([f32; 2], [f32; 2], [f32; 2]) {
        (
            self.script_pos,
            std::mem::take(&mut self.pointer_delta),
            std::mem::take(&mut self.scroll),
        )
    }

    pub fn discard_edges(&mut self) {
        self.discard_gameplay_edges();
        self.pressed_mouse_in_viewport.fill(false);
        // 暂停 / 失焦期间指针仍在移动与滚轮，恢复第一步不能把它们一次性结算给脚本。
        self.pointer_delta = [0.0; 2];
        self.scroll = [0.0; 2];
        self.discard_ui_edges();
    }

    /// 重绘比固定步快时保留边沿，一次补多步时也只取走一次。
    pub fn take_ui_input(&mut self) -> HostUiInput {
        if std::mem::take(&mut self.cancel_pointer) {
            self.pointer_edges.insert(0, UiPointerEdge::Release(None));
        }
        HostUiInput {
            viewport: self.resolution,
            position: self.pointer,
            primary_down: self.primary_down,
            pointer_edges: std::mem::take(&mut self.pointer_edges),
            navigation: self.navigation.take(),
            confirm: std::mem::take(&mut self.confirm),
        }
    }

    pub fn discard_ui_edges(&mut self) {
        self.pointer_edges.clear();
        // Pause、失焦和视口消失时取消已有捕获，不能在原位置合成点击。
        self.cancel_pointer = true;
        self.navigation = None;
        self.confirm = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Modifiers, RawInput};

    #[test]
    fn layout_coordinates_and_keyboard_edges_use_the_displayed_viewport() {
        let area = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(640.0, 420.0));
        let viewport = fit_viewport(area, DEFAULT_UI_VIEWPORT).unwrap();
        assert_eq!(viewport.min, Pos2::new(10.0, 50.0));
        assert_eq!(viewport.size(), Vec2::new(640.0, 360.0));

        let ctx = Context::default();
        let mut state = WindowInput::default();
        let sample = |state: &mut WindowInput, events| {
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| state.sample(ctx, Some(viewport)),
            );
        };
        let key = |key, pressed, repeat| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers: Modifiers::NONE,
        };
        sample(
            &mut state,
            vec![
                Event::PointerMoved(viewport.center()),
                key(Key::ArrowRight, true, false),
                key(Key::Enter, true, false),
            ],
        );
        let input = state.take_ui_input();
        assert_eq!(input.position, Some([640.0, 360.0]));
        assert_eq!(input.navigation, Some("right"));
        assert!(input.confirm);
        assert!(state.gameplay().keys.contains(&KeyCode::ArrowRight));

        sample(
            &mut state,
            vec![
                Event::PointerMoved(area.min),
                key(Key::ArrowRight, true, true),
                key(Key::Enter, true, true),
            ],
        );
        assert_eq!(state.take_ui_input(), HostUiInput::default());
        assert!(state.gameplay().keys.contains(&KeyCode::ArrowRight));
        sample(
            &mut state,
            vec![
                key(Key::ArrowRight, false, false),
                key(Key::Enter, false, false),
            ],
        );
        assert!(state.gameplay().keys.is_empty());
    }
}
