//! 读取玩家目录只在父模块隔离出的子进程进行。按 XInput 采样边界操作真正的菜单和游戏。
use super::*;
use window::{words, InputDevice::*};
use xgc_sim::{
    Binding,
    PadButton::{self, *},
    PadState,
};

fn sample_pad(buttons: &[PadButton]) -> Option<PadState> {
    let mut state = PadState::default();
    for &button in buttons {
        state.set_button(button, true);
    }
    Some(state)
}

fn press(app: &mut PlayerApp, button: PadButton) {
    app.menu_pad(sample_pad(&[]));
    assert!(app.menu_pad(sample_pad(&[button])));
}

fn click(app: &mut PlayerApp, text: &str) {
    let ui = app.overlay([1280, 720]);
    let p = ui.center(text);
    app.overlay_click(&ui, p, true);
    app.overlay_click(&ui, p, false);
}

pub(super) fn verify(root: &Path, file: &Path) {
    let path = root.join("input.ron");
    let defaults = fs::read(&path).unwrap();
    let source = r#"InputMap(
       actions:{"Jump":[Key(Space),Pad(South),Mouse(Left),Pad(North)],"Use":[Pad(East),Pad(LeftBumper)]},
       axes:{"MoveX":(positive:[Pad(DpadRight),Analog(LeftX)],negative:[Pad(DpadLeft)])})"#;
    fs::write(&path, source).unwrap();
    let mut app = launch(root);
    let original = fs::read(file).unwrap();
    app.gameplay_pad(sample_pad(&[Start]));
    assert!(app.modal());
    let lang = app.settings.values().unwrap().language;
    // 按住 Start 不能穿过暂停边界。全程只用手柄进入手柄页并开始学习。
    assert!(!app.menu_pad(sample_pad(&[Start])));
    for button in [DpadRight, DpadRight, DpadRight, South, DpadDown, South] {
        press(&mut app, button);
    }
    app.overlay([1280, 720])
        .center(lang.select(words::PRESS_PAD));
    assert!(!app.menu_pad(sample_pad(&[South])));
    app.hardware_key(winit::keyboard::KeyCode::KeyF, true, false);
    app.menu_pad(sample_pad(&[]));
    assert!(!app.menu_pad(sample_pad(&[North, South])));
    assert!(!app.menu_pad(sample_pad(&[North])));
    press(&mut app, LeftBumper);
    let rows = app.settings.bindings(Controller);
    assert_eq!(rows[0].label(), "LB");
    assert!(rows[0].shared && rows[1].shared, "忽略了 Use 的备用按钮");
    assert!(!rows[2].shared);
    assert_eq!(app.settings.bindings(Keyboard)[0].label(), "J");
    click(&mut app, lang.select(words::RESET_ONE));
    assert_eq!(app.settings.bindings(Controller)[0].label(), "A");
    click(&mut app, "A");
    press(&mut app, West);
    click(&mut app, lang.select(words::RESET_PAD));
    assert_eq!(app.settings.bindings(Keyboard)[0].label(), "J");
    assert_eq!(app.settings.bindings(Controller)[0].label(), "A");
    // 正在录入时拔出，重插不能提交新按钮。再次点击再用 B 录入，B 不应关闭菜单。
    click(&mut app, "A");
    assert!(app.menu_pad(None));
    app.menu_pad(sample_pad(&[West]));
    assert_eq!(app.settings.bindings(Controller)[0].label(), "A");
    click(&mut app, "A");
    press(&mut app, East);
    assert!(app.settings.bindings(Controller)[0].shared);
    press(&mut app, East);
    assert!(!app.modal());
    assert_eq!(fs::read(file).unwrap(), original);
    assert_eq!(app.frames, 0);
    app.gameplay_pad(sample_pad(&[South]));
    assert!(app.input.gameplay().pad.as_ref().unwrap().is_neutral());

    app.gameplay_pad(sample_pad(&[]));
    app.gameplay_pad(sample_pad(&[Start]));
    click(&mut app, lang.select(words::PAD));
    click(&mut app, "A");
    press(&mut app, West);
    click(&mut app, "D-pad Right");
    press(&mut app, RightTrigger);
    assert!(app.settings.bindings(Controller).iter().all(|r| !r.shared));
    let backup = file.with_extension("bak");
    fs::rename(file, &backup).unwrap();
    fs::create_dir(file).unwrap();
    click(&mut app, lang.select(words::APPLY));
    assert!(app.settings.failed());
    assert_eq!(app.settings.bindings(Controller)[0].label(), "X");
    assert_eq!(
        app.input_map.as_ref().unwrap().actions["Jump"][1],
        Binding::Pad(South)
    );
    fs::remove_dir(file).unwrap();
    fs::rename(&backup, file).unwrap();
    click(&mut app, lang.select(words::APPLY));
    assert!(!app.modal());
    assert_eq!(app.frames, 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    let mut reopened = launch(root);
    let map = reopened.input_map.as_ref().unwrap();
    assert_eq!(
        map.actions["Jump"],
        [
            Binding::Key(xgc_sim::KeyCode::KeyJ),
            Binding::Pad(West),
            Binding::Mouse(xgc_sim::MouseButton::Left),
            Binding::Pad(North)
        ]
    );
    assert_eq!(
        map.axes["MoveX"].positive,
        [
            Binding::Pad(RightTrigger),
            Binding::Analog(xgc_sim::PadAxis::LeftX)
        ]
    );
    assert_eq!(map.axes["MoveX"].negative, [Binding::Pad(DpadLeft)]);
    for (button, expected) in [(South, 0.), (West, 7.)] {
        reopened.gameplay_pad(sample_pad(&[button]));
        reopened.step().unwrap();
        let world = reopened.runner.as_ref().unwrap().world();
        let key = world.entity_keys().next().unwrap().1;
        assert_eq!(world.get::<Transform>(key).unwrap().position[0], expected);
    }
    reopened
        .input_map
        .as_mut()
        .unwrap()
        .actions
        .insert("Menu".into(), vec![Binding::Pad(Start)]);
    reopened.gameplay_pad(sample_pad(&[Start]));
    assert!(!reopened.modal());
    assert!(reopened
        .input_map
        .as_ref()
        .unwrap()
        .action_down("Menu", reopened.input.gameplay()));
    use winit::keyboard::KeyCode as Key;
    reopened.hardware_key(Key::Escape, true, false);
    click(&mut reopened, lang.select(words::KEYS));
    click(&mut reopened, "J");
    let keys = [Key::AltLeft, Key::ControlRight, Key::ShiftLeft, Key::KeyK];
    for key in keys {
        reopened.hardware_key(key, true, false);
    }
    for key in keys.into_iter().rev() {
        reopened.hardware_key(key, false, false);
    }
    click(&mut reopened, lang.select(words::APPLY));
    let mut saved = launch(root);
    assert_eq!(
        saved.runner.as_ref().unwrap().game_text().bindings["Jump"],
        "Ctrl+Alt+Shift+K"
    );
    assert_eq!(
        saved.input_map.as_ref().unwrap().actions["Jump"][1],
        Binding::Pad(West)
    );
    // 少一个修饰键时不能执行，使用左右另一侧的等效修饰键仍可触发。
    for (ctrl, expected) in [(false, 0.), (true, 7.)] {
        saved.hardware_key(Key::AltRight, true, false);
        saved.hardware_key(Key::ShiftRight, true, false);
        if ctrl {
            saved.hardware_key(Key::ControlLeft, true, false);
        }
        saved.hardware_key(Key::KeyK, true, false);
        saved.hardware_key(Key::KeyK, false, false);
        saved.step().unwrap();
        let world = saved.runner.as_ref().unwrap().world();
        let key = world.entity_keys().next().unwrap().1;
        assert_eq!(world.get::<Transform>(key).unwrap().position[0], expected);
    }
    fs::write(path, defaults).unwrap();
    fs::write(file, original).unwrap();
}
