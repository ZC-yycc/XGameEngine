//! 编辑器 Play 的输入采样、视口和字体。
use super::*;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2};
/// 编辑器先用 egui 的西文与符号，再用系统字体，最后补齐随包字形。
pub fn install_fonts(ctx: &egui::Context) {
    install_window_fonts(
        ctx,
        [
            ("system-cjk", xgc_render::load_system_cjk_font()),
            ("system-kr", xgc_render::load_system_korean_font()),
        ],
    );
}

pub(super) fn install_window_fonts(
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

pub(super) const KEY_CODES: &[(Key, KeyCode)] = &[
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

impl WindowInput {
    /// 编辑器工具和控件回归使用与真实按键相同的映射。
    pub fn replay_key(&mut self, key: Key, pressed: bool) {
        if let Some(&(_, code)) = KEY_CODES.iter().find(|(k, _)| *k == key) {
            self.key(code, pressed);
        }
    }

    /// 坐标按完整图像换算。像素检视时，裁去的区域包括其他窗口，不能再接收 HUD 和游戏输入。
    pub fn set_display(&mut self, size: [u32; 2], clip: Option<Rect>) {
        if self.clip != clip && self.touching() {
            self.discard_ui_edges();
        }
        self.clip = clip;
        self.resize(size);
    }

    /// 工作窗口失焦时清空捕获，已按住的键只发一次松开。
    /// 返回游戏不能把在搜索框里按住的键当作新的按下。
    pub fn release(&mut self, ctx: &egui::Context) {
        self.wait_for_neutral = true;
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
                // egui 的窗口失焦会取消未消费的键鼠边沿，不得再合成一次松开。
                self.gameplay_edges.cancel_keys();
                self.gameplay.keys.clear();
                self.gameplay.mouse.clear();
                self.lose_focus();
                return;
            }
            if viewport.is_some() {
                self.poll_controller();
            } else {
                self.set_pad(None);
            }
            self.blocked_keys.retain(|key| input.key_down(*key));
            // egui-winit 会为同一触点再发一组鼠标事件。触摸期间只从 Touch 生成主指针。
            let touch_frame = self.touching()
                || input
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::Touch { .. }));
            let next_pointer = input.pointer.hover_pos().and_then(|pos| {
                logical_point(
                    viewport?,
                    pos,
                    self.resolution.unwrap_or(DEFAULT_UI_VIEWPORT),
                    self.clip,
                )
            });
            if !touch_frame {
                self.move_to(next_pointer);
            }
            if viewport.is_some() {
                self.wheel([input.raw_scroll_delta.x, input.raw_scroll_delta.y]);
            } else {
                self.pointer_delta = [0.; 2];
                self.scroll = [0.; 2];
            }
            if !touch_frame {
                self.primary_down = input.pointer.button_down(PointerButton::Primary);
            }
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
                if touch_frame && button == PointerButton::Primary {
                    continue;
                }
                if self.pointer.is_some() && input.pointer.button_down(button) {
                    self.gameplay.mouse.insert(code);
                } else {
                    self.gameplay.mouse.remove(&code);
                }
            }
            for event in &input.events {
                match *event {
                    Event::Touch {
                        id,
                        phase,
                        pos,
                        force,
                        ..
                    } => {
                        let point = viewport.and_then(|r| {
                            logical_point(
                                r,
                                pos,
                                self.resolution.unwrap_or(DEFAULT_UI_VIEWPORT),
                                self.clip,
                            )
                        });
                        let phase = match phase {
                            egui::TouchPhase::Start => TouchPhase::Start,
                            egui::TouchPhase::Move => TouchPhase::Move,
                            egui::TouchPhase::End => TouchPhase::End,
                            egui::TouchPhase::Cancel => TouchPhase::Cancel,
                        };
                        self.touch(id.0, phase, point, force.unwrap_or(0.));
                    }
                    Event::PointerButton {
                        button: PointerButton::Primary,
                        ..
                    } if touch_frame => {}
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
                        if let Some(&(_, code)) = KEY_CODES.iter().find(|&&(k, _)| k == key) {
                            self.record_key(
                                code,
                                pressed,
                                [modifiers.shift, modifiers.ctrl, modifiers.alt],
                                viewport.is_some() && !modifiers.command,
                            );
                        }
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
        if let Some(&(_, button)) = MOUSE_BUTTONS.iter().find(|(key, _)| *key == button) {
            self.pointer_button(button, pressed, point, viewport.is_some());
        }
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
