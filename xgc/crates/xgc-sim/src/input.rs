//! 输入映射：解析项目 `input.ron`，把键鼠和手柄状态折叠成动作与轴。

mod pad;
pub use pad::{PadAxis, PadButton, PadState};

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyCode {
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ShiftLeft,
    ShiftRight,
    ControlLeft,
    ControlRight,
    AltLeft,
    AltRight,
    KeyA,
    KeyB,
    KeyC,
    KeyD,
    KeyE,
    KeyF,
    KeyG,
    KeyH,
    KeyI,
    KeyJ,
    KeyK,
    KeyL,
    KeyM,
    KeyN,
    KeyO,
    KeyP,
    KeyQ,
    KeyR,
    KeyS,
    KeyT,
    KeyU,
    KeyV,
    KeyW,
    KeyX,
    KeyY,
    KeyZ,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct Combo {
    pub key: KeyCode,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shift: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub control: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alt: bool,
}

#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
pub enum Binding {
    Key(KeyCode),
    Mouse(MouseButton),
    Combo(Combo),
    Pad(PadButton),
    Analog(PadAxis),
}

impl From<Combo> for Binding {
    fn from(chord: Combo) -> Self {
        if chord.control || chord.alt || chord.shift {
            Self::Combo(chord)
        } else {
            Self::Key(chord.key)
        }
    }
}

impl Binding {
    pub fn is_keyboard(&self) -> bool {
        matches!(self, Self::Key(_) | Self::Combo(_))
    }

    /// 只按主键触发的绑定也接收带修饰键的输入，两个精确组合则必须完全相同。
    pub fn overlaps(&self, right: &Binding) -> bool {
        match (self, right) {
            (Binding::Key(key), Binding::Combo(combo))
            | (Binding::Combo(combo), Binding::Key(key)) => *key == combo.key,
            (Binding::Pad(PadButton::LeftTrigger), Binding::Analog(PadAxis::LeftTrigger))
            | (Binding::Analog(PadAxis::LeftTrigger), Binding::Pad(PadButton::LeftTrigger))
            | (Binding::Pad(PadButton::RightTrigger), Binding::Analog(PadAxis::RightTrigger))
            | (Binding::Analog(PadAxis::RightTrigger), Binding::Pad(PadButton::RightTrigger)) => {
                true
            }
            _ => self == right,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct Axis {
    #[serde(default)]
    pub positive: Vec<Binding>,
    #[serde(default)]
    pub negative: Vec<Binding>,
}

/// 由游戏自身的暂停状态决定，和编辑器的暂停、单步无关。
#[derive(Clone, Copy, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
pub enum InputContext {
    #[default]
    Always,
    Gameplay,
    PausedMenu,
}

impl InputContext {
    pub fn active(self, paused: bool) -> bool {
        match self {
            Self::Always => true,
            Self::Gameplay => !paused,
            Self::PausedMenu => paused,
        }
    }

    pub fn overlaps(self, other: Self) -> bool {
        self == other || self == Self::Always || other == Self::Always
    }
}

#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct InputMap {
    #[serde(default)]
    pub actions: BTreeMap<String, Vec<Binding>>,
    #[serde(default)]
    pub axes: BTreeMap<String, Axis>,
    /// 轴的两个方向共享作用范围。没有指定范围的动作和轴始终可用。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contexts: BTreeMap<String, InputContext>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputState {
    pub keys: BTreeSet<KeyCode>,
    pub mouse: BTreeSet<MouseButton>,
    pub pad: Option<PadState>,
}

#[derive(Clone, Copy, Debug)]
pub enum InputEdge {
    Key {
        code: KeyCode,
        pressed: bool,
        /// 按下主键时的 Shift、Control、Alt。松开边沿沿用同一组修饰位。
        modifiers: [bool; 3],
    },
    Mouse {
        button: MouseButton,
        pressed: bool,
    },
    Pad {
        button: PadButton,
        pressed: bool,
    },
}

/// 事件可以跨越多个重绘和模拟步。一次按键从按下到松开只能属于同一个精确组合。
#[derive(Default)]
pub struct InputEdges {
    pending: Vec<InputEdge>,
    chords: BTreeMap<KeyCode, [bool; 3]>,
}

impl InputEdges {
    pub fn pending(&self) -> &[InputEdge] {
        &self.pending
    }

    /// 消费本步事件，保留尚未松开的组合键。
    pub fn next_step(&mut self) {
        self.pending.clear();
    }

    pub fn cancel_keys(&mut self) {
        self.chords.clear();
    }

    pub fn push(&mut self, mut edge: InputEdge) {
        if let InputEdge::Key {
            code,
            pressed,
            ref mut modifiers,
        } = edge
        {
            if pressed {
                if modifiers.iter().any(|&down| down) {
                    self.chords.insert(code, *modifiers);
                } else {
                    self.chords.remove(&code);
                }
            } else {
                *modifiers = self.chords.remove(&code).unwrap_or_default();
            }
        }
        self.pending.push(edge);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActionInput {
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
}

/// 默认映射和玩家覆盖共用动作身份。名字可能在工程后续版本里消失。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, serde::Serialize)]
pub enum BindingTarget {
    Action(String),
    Positive(String),
    Negative(String),
}

impl BindingTarget {
    pub fn name(&self) -> &str {
        match self {
            Self::Action(name) | Self::Positive(name) | Self::Negative(name) => name,
        }
    }

    pub fn bindings_mut<'a>(&self, map: &'a mut InputMap) -> Option<&'a mut Vec<Binding>> {
        match self {
            Self::Action(name) => map.actions.get_mut(name),
            Self::Positive(name) => Some(&mut map.axes.get_mut(name)?.positive),
            Self::Negative(name) => Some(&mut map.axes.get_mut(name)?.negative),
        }
    }

    pub fn bindings<'a>(&self, map: &'a InputMap) -> Option<&'a [Binding]> {
        match self {
            Self::Action(name) => Some(map.actions.get(name)?),
            Self::Positive(name) => Some(&map.axes.get(name)?.positive),
            Self::Negative(name) => Some(&map.axes.get(name)?.negative),
        }
    }
}

impl InputState {
    /// 无窗口调用方提供的是状态快照，从连续采样中提取可观察到的边沿。
    pub fn append_edges_since(&self, previous: &Self, edges: &mut InputEdges) {
        let modifiers = self.modifiers();
        for (current, other, pressed) in [(self, previous, true), (previous, self, false)] {
            if let Some(pad) = &current.pad {
                for &button in pad.buttons() {
                    if !other
                        .pad
                        .as_ref()
                        .is_some_and(|p| p.buttons().contains(&button))
                    {
                        edges.push(InputEdge::Pad { button, pressed });
                    }
                }
            }
            for &code in current.keys.difference(&other.keys) {
                edges.push(InputEdge::Key {
                    code,
                    pressed,
                    modifiers,
                });
            }
            for &button in current.mouse.difference(&other.mouse) {
                edges.push(InputEdge::Mouse { button, pressed });
            }
        }
    }

    pub fn modifiers(&self) -> [bool; 3] {
        [
            [KeyCode::ShiftLeft, KeyCode::ShiftRight],
            [KeyCode::ControlLeft, KeyCode::ControlRight],
            [KeyCode::AltLeft, KeyCode::AltRight],
        ]
        .map(|keys| keys.iter().any(|key| self.keys.contains(key)))
    }
}

impl InputMap {
    /// 作者确认前再用运行时解析器回读一次。避免写出不能由同版播放器加载的映射。
    pub fn to_ron(&self) -> Result<String, String> {
        let mut text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())?;
        text.push('\n');
        if Self::parse_ron(&text)? != *self {
            return Err("输入映射回读不一致".into());
        }
        Ok(text)
    }

    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        std::fs::read_to_string(path)
            .map_err(|err| format!("读取输入映射失败：{err}"))
            .and_then(|text| Self::parse_ron(&text))
            .map_err(|err| format!("{}：{err}", path.display()))
    }

    pub fn parse_ron(text: &str) -> Result<Self, String> {
        let map: Self = ron::from_str(text).map_err(|err| format!("输入映射解析失败：{err}"))?;
        for name in map.contexts.keys() {
            if map.actions.contains_key(name) == map.axes.contains_key(name) {
                return Err(format!("输入范围 {name} 必须对应唯一的动作或轴"));
            }
        }
        for (name, bindings) in &map.actions {
            if bindings
                .iter()
                .any(|binding| matches!(binding, Binding::Analog(_)))
            {
                return Err(format!(
                    "动作 {name} 不能使用连续轴，请改用 Pad 按钮或在 axes 内声明 Analog"
                ));
            }
        }
        Ok(map)
    }

    pub fn context(&self, name: &str) -> InputContext {
        self.contexts.get(name).copied().unwrap_or_default()
    }

    pub fn action_names(&self) -> Vec<String> {
        self.actions.keys().cloned().collect()
    }

    pub fn axis_names(&self) -> Vec<String> {
        self.axes.keys().cloned().collect()
    }

    pub fn action_down(&self, name: &str, state: &InputState) -> bool {
        self.action_input(name, state, &[]).down
    }

    pub fn action_input(&self, name: &str, state: &InputState, edges: &[InputEdge]) -> ActionInput {
        self.action_with_modifiers(name, state, edges, state.modifiers())
    }

    /// 切换范围会屏蔽仍按住的主键。新组合键的修饰位仍取自设备，与按下边沿一致。
    pub fn action_with_modifiers(
        &self,
        name: &str,
        state: &InputState,
        edges: &[InputEdge],
        modifiers: [bool; 3],
    ) -> ActionInput {
        let Some(bindings) = self.actions.get(name) else {
            return ActionInput::default();
        };
        let mut action = ActionInput {
            down: bindings
                .iter()
                .any(|binding| held(binding, state, modifiers)),
            ..ActionInput::default()
        };
        // 任一绑定的边沿都算，即使同一动作的另一绑定已经按住。
        for edge in edges.iter().copied() {
            if bindings.iter().any(|binding| matches_edge(binding, edge)) {
                match edge {
                    InputEdge::Key { pressed, .. }
                    | InputEdge::Mouse { pressed, .. }
                    | InputEdge::Pad { pressed, .. } => {
                        action.pressed |= pressed;
                        action.released |= !pressed;
                    }
                }
            }
        }
        action
    }

    /// 数字键优先，正负同时按下归零。否则取幅值最大的模拟输入，反向列表反转符号。
    pub fn axis_value(&self, name: &str, state: &InputState) -> f32 {
        self.axis_with_modifiers(name, state, state.modifiers())
    }

    pub fn axis_with_modifiers(&self, name: &str, state: &InputState, modifiers: [bool; 3]) -> f32 {
        let Some(axis) = self.axes.get(name) else {
            return 0.0;
        };
        let positive = axis
            .positive
            .iter()
            .any(|binding| held(binding, state, modifiers));
        let negative = axis
            .negative
            .iter()
            .any(|binding| held(binding, state, modifiers));
        match (positive, negative) {
            (true, false) => 1.0,
            (false, true) => -1.0,
            (true, true) => 0.,
            (false, false) => {
                let Some(pad) = &state.pad else {
                    return 0.;
                };
                let mut value = 0_f32;
                for (bindings, sign) in [(&axis.positive, 1.), (&axis.negative, -1.)] {
                    for binding in bindings {
                        if let Binding::Analog(axis) = binding {
                            let v = pad.axis(*axis);
                            if v.abs() > value.abs() {
                                value = v * sign;
                            }
                        }
                    }
                }
                value
            }
        }
    }
}

impl Combo {
    fn matches(&self, modifiers: [bool; 3]) -> bool {
        [self.shift, self.control, self.alt] == modifiers
    }
}

fn held(binding: &Binding, state: &InputState, modifiers: [bool; 3]) -> bool {
    match binding {
        Binding::Key(key) => state.keys.contains(key),
        Binding::Mouse(button) => state.mouse.contains(button),
        Binding::Pad(button) => state
            .pad
            .as_ref()
            .is_some_and(|pad| pad.buttons().contains(button)),
        Binding::Analog(_) => false,
        Binding::Combo(combo) => state.keys.contains(&combo.key) && combo.matches(modifiers),
    }
}

fn matches_edge(binding: &Binding, edge: InputEdge) -> bool {
    match (binding, edge) {
        (Binding::Key(key), InputEdge::Key { code, .. }) => *key == code,
        (Binding::Mouse(expected), InputEdge::Mouse { button, .. }) => *expected == button,
        (Binding::Pad(expected), InputEdge::Pad { button, .. }) => *expected == button,
        (
            Binding::Combo(combo),
            InputEdge::Key {
                code, modifiers, ..
            },
        ) => combo.key == code && combo.matches(modifiers),
        _ => false,
    }
}
