//! 原生按键与回放文件在固定步之前统一成引擎键码。
use winit::keyboard::KeyCode as Physical;
use xgc_sim::KeyCode;

macro_rules! keys {
    ($($name:ident),*) => {
        pub(crate) fn physical(key: Physical) -> Option<KeyCode> {
            match key {
                $(Physical::$name => Some(KeyCode::$name),)*
                Physical::NumpadEnter => Some(KeyCode::Enter),
                _ => None,
            }
        }

    };
}

keys!(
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
    F12
);
