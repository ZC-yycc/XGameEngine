//! 键鼠、手柄与触摸输入脚本接口。
//!
//! 数据由宿主在每个固定步前写入 `ScriptRuntime::set_raw_input`：窗口侧提供
//! 真实设备采样，无窗口侧默认空白。按键名统一转换成规范名，
//! 让 Lua 通过集合查询状态。未知按键静默返回 false。

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use mlua::{Lua, Value as LuaValue};

use crate::engine_api::View;

/// 宿主写入 ScriptView 的一帧原始输入快照。
///
/// 键名使用 `KeyCode` / `MouseButton` 的 Rust 变体名（如 `KeyW`、`Left`），
/// 进入视图时与 Lua 传入的名字走同一套别名归一化。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawInput {
    pub keys: Vec<String>,
    pub key_presses: Vec<String>,
    pub mouse_buttons: Vec<String>,
    pub mouse_presses: Vec<String>,
    pub mouse_pos: [f32; 2],
    pub mouse_delta: [f32; 2],
    pub scroll: [f32; 2],
    /// 已连接的手柄。空列表表示没有手柄。
    pub pads: Vec<PadInput>,
    /// 当前仍在表里的触点（含 ended/cancelled 那一帧）。
    pub touches: Vec<TouchInput>,
}

/// 一台手柄的一帧原始状态，按钮与轴以规范名标识。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadInput {
    pub buttons: Vec<String>,
    pub axes: Vec<(String, f32)>,
}

/// 一个触点的一帧原始状态；坐标与 `mouse_pos` 同逻辑视口口径。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TouchInput {
    pub id: u64,
    pub position: [f32; 2],
    pub force: f32,
    pub phase: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct InputView {
    keys: BTreeSet<&'static str>,
    key_presses: BTreeSet<&'static str>,
    mouse: BTreeSet<&'static str>,
    mouse_presses: BTreeSet<&'static str>,
    mouse_pos: [f32; 2],
    mouse_delta: [f32; 2],
    scroll: [f32; 2],
    pads: Vec<PadView>,
    touches: BTreeMap<u64, TouchView>,
}

/// 视图内一台已连接手柄；轴按规范名存储，重复注入时后者覆盖前者。
#[derive(Clone, Debug, Default)]
pub(crate) struct PadView {
    buttons: BTreeSet<&'static str>,
    axes: BTreeMap<&'static str, f32>,
}

/// 视图内一个触点；`finished` 用于 `touch_count` 排除本帧刚结束的手指，
/// 但原条目仍保留供同帧 `touch(id)` 读取 ended/cancelled 相位。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TouchView {
    position: [f32; 2],
    force: f32,
    phase: &'static str,
    finished: bool,
}

impl InputView {
    pub(crate) fn from_raw(raw: &RawInput) -> Self {
        let canonical = |names: &[String], parser: fn(&str) -> Option<&'static str>| {
            names.iter().filter_map(|name| parser(name)).collect()
        };
        Self {
            keys: canonical(&raw.keys, canonical_key),
            key_presses: canonical(&raw.key_presses, canonical_key),
            mouse: canonical(&raw.mouse_buttons, canonical_mouse),
            mouse_presses: canonical(&raw.mouse_presses, canonical_mouse),
            mouse_pos: finite(raw.mouse_pos),
            mouse_delta: finite(raw.mouse_delta),
            scroll: finite(raw.scroll),
            pads: raw
                .pads
                .iter()
                .map(|pad| PadView {
                    buttons: pad
                        .buttons
                        .iter()
                        .filter_map(|name| canonical_pad_button(name))
                        .collect(),
                    axes: pad
                        .axes
                        .iter()
                        .filter_map(|(name, value)| {
                            let axis = canonical_pad_axis(name)?;
                            Some((axis, sanitize_axis(axis, *value)))
                        })
                        .collect(),
                })
                .collect(),
            touches: raw
                .touches
                .iter()
                .filter_map(|touch| {
                    let (phase, finished) = canonical_touch_phase(&touch.phase)?;
                    Some((
                        touch.id,
                        TouchView {
                            position: finite(touch.position),
                            force: sanitize_force(touch.force),
                            phase,
                            finished,
                        },
                    ))
                })
                .collect(),
        }
    }

    pub(crate) fn key_down(&self, name: &str) -> bool {
        canonical_key(name).is_some_and(|key| self.keys.contains(key))
    }

    pub(crate) fn key_pressed(&self, name: &str) -> bool {
        canonical_key(name).is_some_and(|key| self.key_presses.contains(key))
    }

    pub(crate) fn mouse_down(&self, name: &str) -> bool {
        canonical_mouse(name).is_some_and(|button| self.mouse.contains(button))
    }

    pub(crate) fn mouse_pressed(&self, name: &str) -> bool {
        canonical_mouse(name).is_some_and(|button| self.mouse_presses.contains(button))
    }

    pub(crate) fn pad_connected(&self) -> bool {
        !self.pads.is_empty()
    }

    pub(crate) fn pad_button_down(&self, name: &str) -> bool {
        canonical_pad_button(name)
            .is_some_and(|button| self.pads.iter().any(|pad| pad.buttons.contains(button)))
    }

    pub(crate) fn pad_axis(&self, name: &str) -> f32 {
        let Some(axis) = canonical_pad_axis(name) else {
            return 0.0;
        };
        let mut best = 0.0f32;
        for pad in &self.pads {
            let value = pad.axes.get(axis).copied().unwrap_or(0.0);
            if value.abs() > best.abs() {
                best = value;
            }
        }
        best
    }

    pub(crate) fn touch_count(&self) -> usize {
        self.touches
            .values()
            .filter(|touch| !touch.finished)
            .count()
    }

    pub(crate) fn touch(&self, id: u64) -> Option<TouchView> {
        self.touches.get(&id).copied()
    }
}

fn finite(value: [f32; 2]) -> [f32; 2] {
    [
        if value[0].is_finite() { value[0] } else { 0.0 },
        if value[1].is_finite() { value[1] } else { 0.0 },
    ]
}

fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

/// 键名统一为 `KeyCode` 变体的小写形式。脚本还可用 `W`、`Up`、`Left Shift` 等显示名。
pub(crate) fn canonical_key(name: &str) -> Option<&'static str> {
    let normalized = normalize(name);
    if normalized.is_empty() {
        return None;
    }
    let mut letters = b"abcdefghijklmnopqrstuvwxyz".iter();
    for letter in &mut letters {
        let lower = *letter as char;
        let key = match lower {
            'a' => "keya",
            'b' => "keyb",
            'c' => "keyc",
            'd' => "keyd",
            'e' => "keye",
            'f' => "keyf",
            'g' => "keyg",
            'h' => "keyh",
            'i' => "keyi",
            'j' => "keyj",
            'k' => "keyk",
            'l' => "keyl",
            'm' => "keym",
            'n' => "keyn",
            'o' => "keyo",
            'p' => "keyp",
            'q' => "keyq",
            'r' => "keyr",
            's' => "keys",
            't' => "keyt",
            'u' => "keyu",
            'v' => "keyv",
            'w' => "keyw",
            'x' => "keyx",
            'y' => "keyy",
            'z' => "keyz",
            _ => unreachable!(),
        };
        if normalized == lower.to_string() || normalized == key {
            return Some(key);
        }
    }
    let key = match normalized.as_str() {
        "digit0" | "0" => "digit0",
        "digit1" | "1" => "digit1",
        "digit2" | "2" => "digit2",
        "digit3" | "3" => "digit3",
        "digit4" | "4" => "digit4",
        "digit5" | "5" => "digit5",
        "digit6" | "6" => "digit6",
        "digit7" | "7" => "digit7",
        "digit8" | "8" => "digit8",
        "digit9" | "9" => "digit9",
        "f1" => "f1",
        "f2" => "f2",
        "f3" => "f3",
        "f4" => "f4",
        "f5" => "f5",
        "f6" => "f6",
        "f7" => "f7",
        "f8" => "f8",
        "f9" => "f9",
        "f10" => "f10",
        "f11" => "f11",
        "f12" => "f12",
        "space" => "space",
        "enter" => "enter",
        "escape" | "esc" => "escape",
        "tab" => "tab",
        "backspace" => "backspace",
        "delete" => "delete",
        "arrowup" | "up" => "arrowup",
        "arrowdown" | "down" => "arrowdown",
        "arrowleft" | "left" => "arrowleft",
        "arrowright" | "right" => "arrowright",
        "shiftleft" | "leftshift" => "shiftleft",
        "shiftright" | "rightshift" => "shiftright",
        "controlleft" | "leftctrl" | "leftcontrol" => "controlleft",
        "controlright" | "rightctrl" | "rightcontrol" => "controlright",
        "altleft" | "leftalt" => "altleft",
        "altright" | "rightalt" => "altright",
        _ => return None,
    };
    Some(key)
}

/// 持久化使用 `left_bumper` 等规范名，脚本入口额外接受 `lb`、`a` 等简写。
pub(crate) fn canonical_pad_button(name: &str) -> Option<&'static str> {
    match pad_key(name).as_str() {
        "south" | "a" => Some("south"),
        "east" | "b" => Some("east"),
        "west" | "x" => Some("west"),
        "north" | "y" => Some("north"),
        "left_bumper" | "lb" => Some("left_bumper"),
        "right_bumper" | "rb" => Some("right_bumper"),
        "left_trigger" | "lt" => Some("left_trigger"),
        "right_trigger" | "rt" => Some("right_trigger"),
        "select" | "back" => Some("select"),
        "start" => Some("start"),
        "guide" | "mode" => Some("guide"),
        "left_stick" | "l3" => Some("left_stick"),
        "right_stick" | "r3" => Some("right_stick"),
        "dpad_up" | "up" => Some("dpad_up"),
        "dpad_down" | "down" => Some("dpad_down"),
        "dpad_left" | "left" => Some("dpad_left"),
        "dpad_right" | "right" => Some("dpad_right"),
        _ => None,
    }
}

pub(crate) fn canonical_pad_axis(name: &str) -> Option<&'static str> {
    match pad_key(name).as_str() {
        "left_x" | "lx" => Some("left_x"),
        "left_y" | "ly" => Some("left_y"),
        "right_x" | "rx" => Some("right_x"),
        "right_y" | "ry" => Some("right_y"),
        "left_trigger" | "lt" => Some("left_trigger"),
        "right_trigger" | "rt" => Some("right_trigger"),
        _ => None,
    }
}

fn pad_key(name: &str) -> String {
    name.trim().to_ascii_lowercase().replace(['-', ' '], "_")
}

/// 输入采样时将扳机钳制到 `[0,1]`、摇杆钳制到 `[-1,1]`，
/// 非有限值归零，否则 NaN 会沿输入流进角色位移和相机。
fn sanitize_axis(axis: &str, value: f32) -> f32 {
    let value = if value.is_finite() { value } else { 0.0 };
    if matches!(axis, "left_trigger" | "right_trigger") {
        value.clamp(0.0, 1.0)
    } else {
        value.clamp(-1.0, 1.0)
    }
}

fn sanitize_force(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn canonical_touch_phase(name: &str) -> Option<(&'static str, bool)> {
    match name.trim().to_ascii_lowercase().as_str() {
        "started" => Some(("started", false)),
        "moved" => Some(("moved", false)),
        "stationary" => Some(("stationary", false)),
        "ended" => Some(("ended", true)),
        "cancelled" | "canceled" => Some(("cancelled", true)),
        _ => None,
    }
}

pub(crate) fn canonical_mouse(name: &str) -> Option<&'static str> {
    match normalize(name).as_str() {
        "left" | "mouseleft" | "lmb" | "0" => Some("left"),
        "right" | "mouseright" | "rmb" | "1" => Some("right"),
        "middle" | "mousemiddle" | "mmb" | "2" => Some("middle"),
        _ => None,
    }
}

pub(crate) fn register(lua: &Lua, view: &View) -> Result<(), String> {
    let globals = lua.globals();
    for (name, down) in [("key_down", true), ("key_pressed", false)] {
        let target = Rc::clone(view);
        globals
            .set(
                name,
                lua.create_function(move |_, (_ctx, key): (LuaValue, String)| {
                    let input = target.borrow();
                    Ok(if down {
                        input.input.key_down(&key)
                    } else {
                        input.input.key_pressed(&key)
                    })
                })
                .map_err(|err| err.to_string())?,
            )
            .map_err(|err| err.to_string())?;
    }
    for (name, down) in [("mouse_down", true), ("mouse_pressed", false)] {
        let target = Rc::clone(view);
        globals
            .set(
                name,
                lua.create_function(move |_, (_ctx, button): (LuaValue, String)| {
                    let input = target.borrow();
                    Ok(if down {
                        input.input.mouse_down(&button)
                    } else {
                        input.input.mouse_pressed(&button)
                    })
                })
                .map_err(|err| err.to_string())?,
            )
            .map_err(|err| err.to_string())?;
    }
    for (name, field) in [
        ("mouse_pos", "pos"),
        ("mouse_delta", "delta"),
        ("scroll", "scroll"),
    ] {
        let target = Rc::clone(view);
        globals
            .set(
                name,
                lua.create_function(move |lua, _ctx: LuaValue| {
                    let input = target.borrow();
                    let value = match field {
                        "pos" => input.input.mouse_pos,
                        "delta" => input.input.mouse_delta,
                        _ => input.input.scroll,
                    };
                    vec2_table(lua, value)
                })
                .map_err(|err| err.to_string())?,
            )
            .map_err(|err| err.to_string())?;
    }
    let pads = Rc::clone(view);
    globals
        .set(
            "pad_connected",
            lua.create_function(move |_, _ctx: LuaValue| Ok(pads.borrow().input.pad_connected()))
                .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    let button_view = Rc::clone(view);
    globals
        .set(
            "pad_button_down",
            lua.create_function(move |_, (_ctx, button): (LuaValue, String)| {
                Ok(button_view.borrow().input.pad_button_down(&button))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    let axis_view = Rc::clone(view);
    globals
        .set(
            "pad_axis",
            lua.create_function(move |_, (_ctx, axis): (LuaValue, String)| {
                Ok(axis_view.borrow().input.pad_axis(&axis))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    let count_view = Rc::clone(view);
    globals
        .set(
            "touch_count",
            lua.create_function(move |_, _ctx: LuaValue| {
                Ok(count_view.borrow().input.touch_count())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    // 设备编号通常不连续，结束当帧也可按编号查询。
    let ids_view = Rc::clone(view);
    globals
        .set(
            "touch_ids",
            lua.create_function(move |lua, _ctx: LuaValue| {
                lua.create_sequence_from(ids_view.borrow().input.touches.keys().copied())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    let touch_view = Rc::clone(view);
    globals
        .set(
            "touch",
            lua.create_function(move |lua, (_ctx, id): (LuaValue, u64)| {
                let touch = touch_view.borrow().input.touch(id);
                Ok(match touch {
                    Some(touch) => {
                        let table = vec2_table(lua, touch.position)?;
                        table.set("force", touch.force)?;
                        table.set("phase", touch.phase)?;
                        Some(table)
                    }
                    None => None,
                })
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    Ok(())
}

fn vec2_table(lua: &Lua, value: [f32; 2]) -> mlua::Result<mlua::Table> {
    let table = lua.create_table()?;
    table.set("x", value[0])?;
    table.set("y", value[1])?;
    Ok(table)
}
