//! 两个宿主回放时应走和真实手柄相同的映射与 UI 边沿。
use super::*;
use xgc_sim::InputMap;

const MAP: &str = r#"InputMap(
    actions: {"Jump": [Key(Space), Pad(South)]},
    axes: {"Walk": (positive: [Key(KeyD), Analog(LeftX)], negative: [Key(KeyA)]),
           "Brake": (positive: [Analog(LeftTrigger)])})"#;

#[test]
fn pad_project_map_retains_keyboard_and_rejects_analog_actions() {
    let map = InputMap::parse_ron(MAP).unwrap();
    let mut input = WindowInput::default();
    input.key(KeyCode::Space, true);
    input.key(KeyCode::KeyD, true);
    assert!(map.action_down("Jump", input.gameplay()));
    assert_eq!(map.axis_value("Walk", input.gameplay()), 1.);
    assert!(InputMap::parse_ron(r#"(actions: {"Bad": [Analog(LeftX)]})"#).is_err());
}

#[test]
fn pad_recording_uses_dead_zone_buttons_navigation_and_disconnect() {
    let recording = Recording::parse(
        "frames 7
1 pad connect
1 axis LeftX 5000
1 axis LeftTrigger 30
2 axis LeftX 20000
2 axis LeftTrigger 255
2 pad South down
3 pad South up
3 pad DpadDown down
4 axis LeftX -32768
5 KeyD down
6 KeyD up
7 pad disconnect",
    )
    .unwrap();
    let map = InputMap::parse_ron(MAP).unwrap();
    let mut input = WindowInput::default();
    for step in 1..=7 {
        for e in recording.edges.iter().filter(|e| e.step == step) {
            e.action.feed(&mut input);
        }
        let axis = map.axis_value("Walk", input.gameplay());
        let brake = map.axis_value("Brake", input.gameplay());
        match step {
            1 | 7 => {
                assert_eq!(axis, 0.);
                assert_eq!(brake, 0.);
            }
            2 | 3 => {
                assert!((0.48..0.50).contains(&axis));
                assert_eq!(brake, 1.);
            }
            4 | 6 => assert_eq!(axis, -1.),
            5 => assert_eq!(axis, 1.),
            _ => unreachable!(),
        }
        assert_eq!(map.action_down("Jump", input.gameplay()), step == 2);
        let ui = input.take_ui_input();
        assert_eq!(ui.confirm, step == 2);
        assert_eq!(ui.navigation, (step == 3).then_some("down"));
    }
}

#[test]
fn pad_focus_and_replug_wait_for_neutral_before_forwarding_held_controls() {
    let map = InputMap::parse_ron(MAP).unwrap();
    let mut active = PadState::default();
    active.set_button(PadButton::South, true);
    active.set_axis(PadAxis::LeftX, 32767).unwrap();
    let mut input = WindowInput::default();
    for unplug in [false, true] {
        input.set_pad(Some(active.clone()));
        assert!(input.take_ui_input().confirm);
        if unplug {
            input.set_pad(None);
        } else {
            input.lose_focus();
        }
        assert!(!map.action_down("Jump", input.gameplay()));
        input.set_pad(Some(active.clone()));
        assert_eq!(
            map.axis_value("Walk", input.gameplay()),
            0.,
            "unplug={unplug}"
        );
        assert!(!input.take_ui_input().confirm);
        input.set_pad(Some(PadState::default()));
    }
}

#[test]
fn pad_bad_sequences_and_ranges_are_rejected_before_capture() {
    for bad in [
        "1 pad South down",
        "1 pad disconnect",
        "1 pad connect\n1 pad connect",
        "1 pad connect\n2 pad Bogus down",
        "1 pad connect\n1 axis LeftX 32768",
        "1 pad connect\n2 axis LeftTrigger -1",
        "1 pad connect\n1 axis LeftTrigger 256",
        "1 pad connect\n1 axis LeftX NaN",
        "1 pad connect\n2 pad disconnect\n3 axis LeftX 1",
    ] {
        assert!(
            Recording::parse(&format!("frames 3\n{bad}")).is_err(),
            "{bad}"
        );
    }
}
