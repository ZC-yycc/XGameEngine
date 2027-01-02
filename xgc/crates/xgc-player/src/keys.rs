//! 回放特有的键名别名。物理键和精确名称来自模拟输入的同一张表。
use xgc_sim::KeyCode;

pub(crate) fn recording(key: &str) -> Option<KeyCode> {
    match key {
        "Down" | "⏷" => Some(KeyCode::ArrowDown),
        "Left" | "⏴" => Some(KeyCode::ArrowLeft),
        "Right" | "⏵" => Some(KeyCode::ArrowRight),
        "Up" | "⏶" => Some(KeyCode::ArrowUp),
        "Esc" => Some(KeyCode::Escape),
        "Return" => Some(KeyCode::Enter),
        _ if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => {
            KeyCode::named(&format!("Key{}", key.to_ascii_uppercase()))
        }
        _ => {
            let digit = key.strip_prefix("Numpad").unwrap_or(key);
            if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() {
                KeyCode::named(&format!("Digit{digit}"))
            } else {
                KeyCode::named(key)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::KeyCode as Physical;

    #[test]
    fn physical_and_recording_keep_the_same_key_names() {
        // 以交接前独立播放器支持的 64 个物理键作为验收样本。
        let samples = [
            Physical::Space,
            Physical::Enter,
            Physical::Escape,
            Physical::Tab,
            Physical::Backspace,
            Physical::Delete,
            Physical::ArrowUp,
            Physical::ArrowDown,
            Physical::ArrowLeft,
            Physical::ArrowRight,
            Physical::ShiftLeft,
            Physical::ShiftRight,
            Physical::ControlLeft,
            Physical::ControlRight,
            Physical::AltLeft,
            Physical::AltRight,
            Physical::KeyA,
            Physical::KeyB,
            Physical::KeyC,
            Physical::KeyD,
            Physical::KeyE,
            Physical::KeyF,
            Physical::KeyG,
            Physical::KeyH,
            Physical::KeyI,
            Physical::KeyJ,
            Physical::KeyK,
            Physical::KeyL,
            Physical::KeyM,
            Physical::KeyN,
            Physical::KeyO,
            Physical::KeyP,
            Physical::KeyQ,
            Physical::KeyR,
            Physical::KeyS,
            Physical::KeyT,
            Physical::KeyU,
            Physical::KeyV,
            Physical::KeyW,
            Physical::KeyX,
            Physical::KeyY,
            Physical::KeyZ,
            Physical::Digit0,
            Physical::Digit1,
            Physical::Digit2,
            Physical::Digit3,
            Physical::Digit4,
            Physical::Digit5,
            Physical::Digit6,
            Physical::Digit7,
            Physical::Digit8,
            Physical::Digit9,
            Physical::F1,
            Physical::F2,
            Physical::F3,
            Physical::F4,
            Physical::F5,
            Physical::F6,
            Physical::F7,
            Physical::F8,
            Physical::F9,
            Physical::F10,
            Physical::F11,
            Physical::F12,
        ];
        assert_eq!(samples.len(), 64);
        for (index, code) in samples.into_iter().enumerate() {
            let name = format!("{code:?}");
            let mapped = xgc_sim::physical_key!(Physical, code).unwrap();
            assert_eq!(mapped as usize, index);
            assert_eq!(recording(&name), Some(mapped));
            assert_eq!(
                serde_json::to_string(&mapped).unwrap(),
                format!(r#""{name}""#)
            );
        }
        for (name, code) in [
            ("Return", KeyCode::Enter),
            ("Esc", KeyCode::Escape),
            ("⏷", KeyCode::ArrowDown),
            ("w", KeyCode::KeyW),
            ("Numpad8", KeyCode::Digit8),
        ] {
            assert_eq!(recording(name), Some(code));
        }
        assert_eq!(
            xgc_sim::physical_key!(Physical, Physical::NumpadEnter),
            Some(KeyCode::Enter)
        );
        assert_eq!(xgc_sim::physical_key!(Physical, Physical::Numpad8), None);
        assert_eq!(xgc_sim::physical_key!(Physical, Physical::F13), None);
        assert_eq!(recording("F13"), None);
        for (key, code) in [
            ("Down", KeyCode::ArrowDown),
            ("Left", KeyCode::ArrowLeft),
            ("Right", KeyCode::ArrowRight),
            ("Up", KeyCode::ArrowUp),
            ("⏴", KeyCode::ArrowLeft),
            ("⏵", KeyCode::ArrowRight),
            ("⏶", KeyCode::ArrowUp),
        ] {
            assert_eq!(recording(key), Some(code));
            assert_eq!(KeyCode::named(key), None);
        }
    }
}
