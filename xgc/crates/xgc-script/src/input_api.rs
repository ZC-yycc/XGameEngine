//! 旧脚本键鼠输入 API：按键 / 鼠标状态与边沿、指针位置、位移和滚轮。
//!
//! 数据由宿主在每个固定步前写入 `ScriptRuntime::set_raw_input`：窗口侧提供
//! 真实设备采样，无窗口侧默认空白。这里把旧端接受的各种键名折叠成固定
//! 规范名，Lua 查询只做集合查找，未知名字静默返回 false（旧端 `key_pressed`
//! / `mouse_*` 也如此；`key_down` 的未知警告依赖引擎日志缓冲，XGC 尚无等价物）。

use std::collections::BTreeSet;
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

/// 把旧脚本键名折叠成规范名。规范名取 XGC `KeyCode` 变体的小写形式；
/// 同时接受旧端 `KeyCode::from_name` 认的显示名（`W` / `Up` / `Left Shift`）。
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
    Ok(())
}

fn vec2_table(lua: &Lua, value: [f32; 2]) -> mlua::Result<mlua::Table> {
    let table = lua.create_table()?;
    table.set("x", value[0])?;
    table.set("y", value[1])?;
    Ok(table)
}
