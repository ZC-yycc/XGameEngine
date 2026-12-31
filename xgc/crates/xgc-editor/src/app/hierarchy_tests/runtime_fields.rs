//! 暂停对照必须读取编辑草稿，换场后即使实体编号相同也不能借用原对象的字段。
use super::{
    egui,
    gpu::{frames_at, press},
    play_diagnostics::editor,
    text,
    unsaved::click,
    visible_text, EditorApp, EditorState, EntityId, World,
};
use std::{path::PathBuf, time::Instant};
use xgc_reflect::{Component, Value};
use xgc_world::Transform;

#[test]
fn runtime_fields_compare_draft_clipboard_lock_and_stop() {
    let (tmp, mut ui) = editor("local n=0;function update(ctx) n=n+1; set_pos(ctx,n,0,0) end");
    let id = EntityId::from_raw(1);
    ui.app
        .state
        .edit_field(id, Transform::ID.0, "position", Value::Vec3([7., 0., 0.]))
        .unwrap();
    ui.app.state.select(Some(id));
    let before = ui.app.state.world().world_data();
    let path = tmp.0.join("showcase.json");
    let bytes = std::fs::read(&path).unwrap();
    for label in ["Play", "Pause", "Step", "Lock", "Compare"] {
        click(&mut ui, label);
    }
    let view = ui.frame(vec![]);
    text(&view, "Read-only snapshot");
    text(&view, "core.transform.position");
    text(&view, "[7, 0, 0]");
    text(&view, "[1, 0, 0]");
    assert_eq!(
        click(&mut ui, "Copy Play").platform_output.copied_text,
        "[1, 0, 0]"
    );
    assert_eq!(
        click(&mut ui, "Copy Edit").platform_output.copied_text,
        "[7, 0, 0]"
    );
    click(&mut ui, "Step");
    ui.app.state.select(None);
    assert_eq!(ui.app.state.inspected(), Some(id));
    assert_eq!(
        click(&mut ui, "Copy Play").platform_output.copied_text,
        "[2, 0, 0]"
    );
    click(&mut ui, "Changed only");
    text(&ui.frame(vec![]), "core.transform.scale");
    click(&mut ui, "Find field");
    ui.frame(vec![egui::Event::Text("scale".into())]);
    assert_eq!(
        click(&mut ui, "Copy Play").platform_output.copied_text,
        "[1, 1, 1]"
    );
    click(&mut ui, "Properties");
    text(&ui.frame(vec![]), "Search properties");
    click(&mut ui, "Stop");
    assert!(visible_text(&ui.frame(vec![]), "Read-only snapshot").is_none());
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), before);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[test]
fn runtime_fields_reject_same_number_in_another_scene() {
    let (tmp, mut ui) = editor("function update(ctx) load_scene(ctx,'empty.json') end");
    let mut target = World::new();
    target.reserve_entity_ids(1);
    target.spawn((
        super::name("Another"),
        Transform {
            position: [99., 0., 0.],
            ..Default::default()
        },
    ));
    xgc_store::save_world(&tmp.0.join("empty.json"), &target.world_data()).unwrap();
    for label in ["Play", "Pause", "Step", "Step"] {
        click(&mut ui, label);
    }
    assert_ne!(ui.app.state.play_scene_generation(), Some(0));
    ui.app.state.select(Some(EntityId::from_raw(1)));
    click(&mut ui, "Compare");
    let out = ui.frame(vec![]);
    text(&out, "Scene changed during Play");
    text(&out, "[99, 0, 0]");
    assert!(visible_text(&out, "Copy Edit").is_none());
    assert_eq!(
        click(&mut ui, "Copy Play").platform_output.copied_text,
        "[99, 0, 0]"
    );
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn runtime_fields_courier_at_three_widths() {
    let project = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap())
        .parent()
        .unwrap()
        .join("Dawnline");
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| dir.join(format!("{tag}-{width}.png"));
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let mut app = EditorApp::new(
            EditorState::load(&project, false).unwrap(),
            Default::default(),
        );
        let id = EntityId::from_raw(1);
        app.state.select(Some(id));
        let before = app.state.world().world_data();
        for label in ["Window", "Game", "Play", "Pause", "Step"] {
            press(width, &mut frame, &mut app, label, None);
        }
        press(
            width,
            &mut frame,
            &mut app,
            "Compare",
            Some(&shot("paused")),
        );
        let (out, _) = frame(&mut app, vec![], Some(&shot("compare")));
        text(&out, "Read-only snapshot");
        text(&out, "Copy Play");
        press(width, &mut frame, &mut app, "Changed only", None);
        let (out, _) = frame(&mut app, vec![], Some(&shot("all")));
        text(&out, "core.transform.position");
        press(width, &mut frame, &mut app, "Step", None);
        assert_eq!(app.state.play_log.step, 2);
        frame(&mut app, vec![], Some(&shot("next")));
        press(width, &mut frame, &mut app, "Stop", None);
        frame(&mut app, vec![], Some(&shot("stop")));
        assert_eq!(app.state.selected(), Some(id));
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.can_undo() && !app.state.is_dirty());
    }
}

#[test]
fn review_session_compare_expires_when_play_restarts_before_a_frame() {
    let (_tmp, mut ui) = editor("function update(ctx) set_pos(ctx,7,0,0) end");
    let id = EntityId::from_raw(1);
    ui.app.state.select(Some(id));
    for label in ["Play", "Pause", "Step", "Compare"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Read-only snapshot");
    let generation = ui.app.state.play_scene_generation();
    ui.app.state.stop();
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    ui.app.state.select(Some(id));
    assert_eq!(ui.app.state.play_scene_generation(), generation);
    let screen = ui.frame(vec![]);
    assert!(ui.app.comparison.is_none(), "新一轮试玩接管了上次的对照");
    text(&screen, "Compare");
    assert!(visible_text(&screen, "Copy Play").is_none());
}
