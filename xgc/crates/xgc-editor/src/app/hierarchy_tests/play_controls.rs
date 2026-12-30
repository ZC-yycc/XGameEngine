//! 固定时钟下核对工具栏、输入释放、最近事件及停止后的返回。
use super::{
    egui,
    gpu::{frames_at, pointer, press},
    key, text,
    unsaved::click,
    visible_text, EditorApp, EditorState, HierarchyUi, World,
};
use std::{
    cell::Cell,
    path::PathBuf,
    time::{Duration, Instant},
};
use xgc_world::{PhysicsBody, Transform};

fn chord(code: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    [true, false]
        .into_iter()
        .map(|pressed| egui::Event::Key {
            key: code,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
        .collect()
}

#[test]
fn play_controls_follow_steps_contacts_and_stop_without_overwriting_editor_tools() {
    let mut world = World::new();
    let trigger = world.spawn((
        Transform::default(),
        PhysicsBody {
            kind: "static".into(),
            is_sensor: true,
            ..Default::default()
        },
    ));
    let body = world.spawn((Transform::default(), PhysicsBody::default()));
    let zone = world.entity(trigger).unwrap();
    let player = world.entity(body).unwrap();
    let mut ui = HierarchyUi::new(world, 1440);
    ui.app.state.select(Some(zone));
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Play Log");
    text(&ui.frame(vec![]), "Play has not started");
    click(&mut ui, "Window");
    click(&mut ui, "Game");
    click(&mut ui, "Play");
    let playing = ui.frame(vec![]);
    text(&playing, "Play copy");
    text(&playing, "Step 0");
    text(&playing, "16.67 ms");
    text(&playing, "No events yet");
    for label in ["Move", "Rotate", "Scale", "Pivot", "World", "Prefabs"] {
        assert!(
            visible_text(&playing, label).is_none(),
            "仍有编辑控件 {label}"
        );
    }
    click(&mut ui, "Pause");
    click(&mut ui, "Step");
    let event = format!("Enter #{zone} + #{player}   Step 1");
    text(&ui.frame(vec![]), "Step 1");
    text(&ui.frame(vec![]), &event);
    click(&mut ui, "Step");
    text(&ui.frame(vec![]), "Step 2");
    assert_eq!(
        ui.app.status.as_deref(),
        Some(format!("Step 2   State {:016x}", ui.app.state.world().state_hash()).as_str())
    );
    text(&ui.frame(vec![]), &event);
    assert!(ui.app.state.world().collision_events().is_empty());
    click(&mut ui, "Stop");
    let edit = ui.frame(vec![]);
    text(&edit, "Pivot");
    assert!(visible_text(&edit, "Play copy").is_none());
    assert_eq!(ui.app.state.selected(), Some(zone));
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn play_controls_focus_release_and_shortcuts_at_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    // 源工程的原生插件必须另行授权。复验只在有独立游戏身份的副本里运行 Lua 与内置系统。
    let temp = crate::scratch::Scratch::new();
    let copy = temp.0.join("Preview");
    EditorState::load(&root, false)
        .unwrap()
        .save_project_as(&copy)
        .unwrap();
    let path = copy.join("project.xgc");
    let mut manifest = xgc_store::load_project(&path).unwrap();
    manifest.native_plugins.clear();
    xgc_store::save_project(&path, &manifest).unwrap();
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| dir.join(format!("{tag}-{width}.png"));
        let clock = Cell::new(Instant::now());
        let mut frame = frames_at(width, height, || clock.get());
        let mut app = EditorApp::new(EditorState::load(&copy, false).unwrap(), Default::default());
        let selected = super::EntityId::from_raw(16);
        app.state.select(Some(selected));
        let before = app.state.world().world_data();
        for label in ["Window", "Game", "Play"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (playing, _) = frame(&mut app, vec![], Some(&shot("play")));
        assert!(app.state.is_playing(), "{:?}", app.status);
        text(&playing, "Game input");
        text(&playing, "Shift+Esc");
        assert!(app.game.focused);
        let release = chord(egui::Key::Escape, egui::Modifiers::SHIFT);
        clock.set(clock.get() + Duration::from_millis(17));
        frame(&mut app, release, None);
        let (released, _) = frame(&mut app, vec![], Some(&shot("released")));
        text(&released, "Editor input");
        assert!(!app.game.focused);
        assert_eq!(app.state.play_log.step, 1);
        let center = app.game.image.unwrap().center();
        frame(&mut app, vec![egui::Event::PointerMoved(center)], None);
        frame(
            &mut app,
            vec![pointer(center, true), pointer(center, false)],
            None,
        );
        assert!(app.game.focused);
        let pause = || {
            chord(
                egui::Key::P,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            )
        };
        frame(&mut app, pause(), None);
        assert!(app.state.is_paused());
        clock.set(clock.get() + Duration::from_secs(2));
        frame(&mut app, vec![], Some(&shot("paused")));
        assert_eq!(app.state.play_log.step, 1);
        frame(
            &mut app,
            chord(
                egui::Key::P,
                egui::Modifiers::COMMAND | egui::Modifiers::ALT,
            ),
            None,
        );
        let (stepped, _) = frame(&mut app, vec![], Some(&shot("step")));
        text(&stepped, "Step 2");
        assert_eq!(app.state.play_log.step, 2);
        assert!(app.state.is_paused());
        frame(&mut app, pause(), None);
        assert!(!app.state.is_paused());
        assert_eq!(app.state.play_log.step, 2);
        frame(&mut app, vec![key(egui::Key::F11)], None);
        frame(&mut app, vec![], Some(&shot("max")));
        assert!(app.immersive);
        frame(
            &mut app,
            chord(egui::Key::P, egui::Modifiers::COMMAND),
            None,
        );
        frame(&mut app, vec![], Some(&shot("stop")));
        assert!(!app.state.is_playing() && !app.immersive);
        assert_eq!(app.state.selected(), Some(selected));
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
        println!("{width} one timed step, one manual step, released and returned");
    }
}
