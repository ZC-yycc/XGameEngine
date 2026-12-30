//! Windows 只跟踪一个活动槽。设备丢失要先送出一次断开，不能无缝继承另一台设备的按键。
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Input::XboxController::*;
use xgc_sim::{PadAxis, PadButton, PadState};

#[derive(Default)]
pub(super) struct Controller {
    slot: Option<u32>,
    last_search: Option<Instant>,
}

impl Controller {
    pub(super) fn poll(&mut self) -> Option<PadState> {
        if let Some(slot) = self.slot {
            let sample = read(slot);
            if sample.is_none() {
                self.slot = None;
                self.last_search = None;
            }
            return sample;
        }
        // 缺席槽的驱动查询可能阻塞，不在每张画面上重新枚举。
        if self
            .last_search
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return None;
        }
        self.last_search = Some(Instant::now());
        for slot in 0..4 {
            if let Some(state) = read(slot) {
                self.slot = Some(slot);
                return Some(state);
            }
        }
        None
    }
}

#[allow(unsafe_code)]
fn read(slot: u32) -> Option<PadState> {
    let mut state = XINPUT_STATE::default();
    // SAFETY: 槽号仅来自 0..4。同步调用期间独占可写的完整结构，失败时不读取输出。
    let result = unsafe { XInputGetState(slot, &mut state) };
    (result == 0).then(|| decode(state.Gamepad))
}

fn decode(p: XINPUT_GAMEPAD) -> PadState {
    use PadButton::*;
    let mut state = PadState::default();
    for (mask, button) in [
        (XINPUT_GAMEPAD_A, South),
        (XINPUT_GAMEPAD_B, East),
        (XINPUT_GAMEPAD_X, West),
        (XINPUT_GAMEPAD_Y, North),
        (XINPUT_GAMEPAD_LEFT_SHOULDER, LeftBumper),
        (XINPUT_GAMEPAD_RIGHT_SHOULDER, RightBumper),
        (XINPUT_GAMEPAD_BACK, Select),
        (XINPUT_GAMEPAD_START, Start),
        (XINPUT_GAMEPAD_LEFT_THUMB, LeftStick),
        (XINPUT_GAMEPAD_RIGHT_THUMB, RightStick),
        (XINPUT_GAMEPAD_DPAD_UP, DpadUp),
        (XINPUT_GAMEPAD_DPAD_DOWN, DpadDown),
        (XINPUT_GAMEPAD_DPAD_LEFT, DpadLeft),
        (XINPUT_GAMEPAD_DPAD_RIGHT, DpadRight),
    ] {
        if p.wButtons & mask != 0 {
            state.set_button(button, true);
        }
    }
    for (axis, raw) in [
        (PadAxis::LeftX, p.sThumbLX),
        (PadAxis::LeftY, p.sThumbLY),
        (PadAxis::RightX, p.sThumbRX),
        (PadAxis::RightY, p.sThumbRY),
        (PadAxis::LeftTrigger, i16::from(p.bLeftTrigger)),
        (PadAxis::RightTrigger, i16::from(p.bRightTrigger)),
    ] {
        state
            .set_axis(axis, raw)
            .expect("原生轴已由设备结构限定范围");
    }
    state
}

#[test]
fn pad_xinput_decodes_sticks_triggers_and_simultaneous_buttons() {
    let state = decode(XINPUT_GAMEPAD {
        wButtons: XINPUT_GAMEPAD_A | XINPUT_GAMEPAD_DPAD_RIGHT | XINPUT_GAMEPAD_START,
        bLeftTrigger: 30,
        bRightTrigger: 255,
        sThumbLX: i16::MIN,
        sThumbLY: i16::MAX,
        sThumbRX: 0,
        sThumbRY: 8689,
    });
    assert_eq!(state.buttons().len(), 4);
    for button in [
        PadButton::South,
        PadButton::DpadRight,
        PadButton::Start,
        PadButton::RightTrigger,
    ] {
        assert!(state.buttons().contains(&button));
    }
    assert_eq!(state.axis(PadAxis::RightY), 0.);
    assert_eq!(state.axis(PadAxis::RightTrigger), 1.);
    assert_eq!(state.axis(PadAxis::LeftTrigger), 0.);
    let [x, y] = [PadAxis::LeftX, PadAxis::LeftY].map(|a| state.axis(a));
    assert!(x < 0. && y > 0. && (x.hypot(y) - 1.).abs() < 0.00001);
}

#[test]
#[ignore = "实机检查 XInput 槽，未连接时不能据此声明外设验收通过"]
fn pad_xinput_report_available_slots() {
    let slots: Vec<_> = (0..4).filter(|&slot| read(slot).is_some()).collect();
    eprintln!("XInput connected slots={slots:?}");
}
