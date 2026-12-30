//! 窗口输入和逻辑视口。两个宿主在同一个固定步边界消费设备边沿。

use xgc_sim::{InputEdge, InputState, KeyCode, MouseButton, DEFAULT_UI_VIEWPORT};
use xgc_world::{HostUiInput, UiPointerEdge};
#[cfg(windows)]
mod controller;
mod settings;
pub use settings::{words, BindingRow, InputDevice, SaveChoice, SettingsMenu};
#[cfg(feature = "editor-window")]
mod editor;
#[cfg(all(test, feature = "editor-window"))]
use editor::install_window_fonts;
#[cfg(feature = "editor-window")]
pub use editor::{fit_viewport, install_fonts};

/// 工程默认按键只能列出 Game 视图可采样的主键。
#[cfg(feature = "editor-window")]
pub fn keyboard_codes() -> impl Iterator<Item = KeyCode> {
    editor::KEY_CODES.iter().map(|(_, key)| *key)
}

#[derive(Default)]
pub struct WindowInput {
    resolution: Option<[u32; 2]>,
    #[cfg(feature = "editor-window")]
    clip: Option<egui::Rect>,
    #[cfg(feature = "editor-window")]
    blocked_keys: Vec<egui::Key>,
    gameplay: InputState,
    #[cfg(windows)]
    controller: controller::Controller,
    wait_for_neutral: bool,
    gameplay_edges: Vec<InputEdge>,
    pressed_mouse_in_viewport: [bool; 3],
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
    /// 仅在接收游玩输入的窗口调用。自动回放不轮询本机设备。
    pub fn poll_controller(&mut self) {
        let pad = self.controller_sample();
        self.set_pad(pad);
    }

    /// 玩家菜单单独消费原始采样，不生成角色动作、脚本事件或游戏画布的点击。
    pub fn controller_sample(&mut self) -> Option<xgc_sim::PadState> {
        #[cfg(windows)]
        {
            self.controller.poll()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// 从操作角色切到菜单或恢复时，持续按住的手柄控件必须先释放。
    pub fn clear_pad_context(&mut self) {
        if let Some(pad) = &self.gameplay.pad {
            self.wait_for_neutral |= !pad.is_neutral();
            self.gameplay.pad = Some(Default::default());
        }
    }

    /// 逐次提交设备采样，固定步之间的短按和拔出时的释放都必须保留。
    pub fn set_pad(&mut self, mut pad: Option<xgc_sim::PadState>) {
        if let Some(sample) = &mut pad {
            if self.wait_for_neutral {
                self.wait_for_neutral = !sample.is_neutral();
                *sample = Default::default();
            }
        } else if self.gameplay.pad.is_some() {
            self.wait_for_neutral = true;
        }
        if self.gameplay.pad == pad {
            return;
        }
        let old = InputState {
            pad: self.gameplay.pad.take(),
            ..Default::default()
        };
        let next = InputState {
            pad,
            ..Default::default()
        };
        let first = self.gameplay_edges.len();
        next.append_edges_since(&old, &mut self.gameplay_edges);
        self.gameplay.pad = next.pad;
        for edge in &self.gameplay_edges[first..] {
            use xgc_sim::PadButton::*;
            if let InputEdge::Pad {
                button,
                pressed: true,
            } = edge
            {
                match button {
                    South => self.confirm = true,
                    DpadUp => self.navigation = Some("up"),
                    DpadDown => self.navigation = Some("down"),
                    DpadLeft => self.navigation = Some("left"),
                    DpadRight => self.navigation = Some("right"),
                    _ => {}
                }
            }
        }
    }

    /// 原生窗口在物理像素空间中命中，与绘制尺寸保持一致。
    pub fn resize(&mut self, size: [u32; 2]) {
        let next = (size != DEFAULT_UI_VIEWPORT).then_some(size);
        if self.resolution != next {
            self.resolution = next;
            self.pointer = None;
            self.discard_ui_edges();
        }
    }

    pub fn lose_focus(&mut self) {
        self.wait_for_neutral = true;
        self.discard_edges();
        let previous = std::mem::take(&mut self.gameplay);
        self.gameplay
            .append_edges_since(&previous, &mut self.gameplay_edges);
        self.pointer = None;
        self.primary_down = false;
    }

    pub fn move_to(&mut self, point: Option<[f32; 2]>) {
        if let (Some(previous), Some(current)) = (self.pointer, point) {
            self.pointer_delta[0] += current[0] - previous[0];
            self.pointer_delta[1] += current[1] - previous[1];
        }
        self.pointer = point;
        if let Some(position) = point {
            self.script_pos = position;
        }
    }

    pub fn wheel(&mut self, delta: [f32; 2]) {
        if self.pointer.is_some() {
            self.scroll[0] += delta[0];
            self.scroll[1] += delta[1];
        }
    }

    pub fn button(&mut self, button: MouseButton, pressed: bool) {
        if button == MouseButton::Left {
            self.primary_down = pressed && self.pointer.is_some();
        }
        self.pointer_button(button, pressed, self.pointer, true);
    }

    fn pointer_button(
        &mut self,
        button: MouseButton,
        pressed: bool,
        point: Option<[f32; 2]>,
        visible: bool,
    ) {
        if button == MouseButton::Left && visible {
            self.pointer_edges.push(if pressed {
                UiPointerEdge::Press(point)
            } else {
                UiPointerEdge::Release(point)
            });
        }
        if pressed && point.is_none() {
            return;
        }
        let active = &mut self.pressed_mouse_in_viewport[button as usize];
        if *active != pressed {
            *active = pressed;
            if pressed {
                self.gameplay.mouse.insert(button);
            } else {
                self.gameplay.mouse.remove(&button);
            }
            self.gameplay_edges
                .push(InputEdge::Mouse { button, pressed });
        }
    }

    pub fn key(&mut self, code: KeyCode, pressed: bool) {
        use KeyCode::*;
        let held =
            |left, right| self.gameplay.keys.contains(&left) || self.gameplay.keys.contains(&right);
        let mods = [
            held(ShiftLeft, ShiftRight),
            held(ControlLeft, ControlRight),
            held(AltLeft, AltRight),
        ];
        self.record_key(code, pressed, mods, true);
    }

    fn record_key(
        &mut self,
        code: KeyCode,
        pressed: bool,
        modifiers: [bool; 3],
        has_viewport: bool,
    ) {
        if self.gameplay.keys.contains(&code) == pressed {
            return;
        }
        self.set_key(code, pressed);
        self.gameplay_edges.push(InputEdge::Key {
            code,
            pressed,
            modifiers,
        });
        if pressed && has_viewport && !modifiers[1] && !modifiers[2] {
            match code {
                KeyCode::Tab => self.navigation = Some("tab"),
                KeyCode::ArrowUp => self.navigation = Some("up"),
                KeyCode::ArrowDown => self.navigation = Some("down"),
                KeyCode::ArrowLeft => self.navigation = Some("left"),
                KeyCode::ArrowRight => self.navigation = Some("right"),
                KeyCode::Enter | KeyCode::Space => self.confirm = true,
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
