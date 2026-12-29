//! 使用完整 XGame 副本投递真实卡片和 Scene 手势，取消不能消耗项目实体号。
use super::{
    egui,
    gpu::{frames_at, pointer, press},
    key, text, EditorApp, EditorState,
};
use crate::{gizmo::project, scratch::Scratch};
use egui::Event::PointerMoved;
use std::{fs, path::PathBuf};
use xgc_world::PrefabInstance;

const CARD: &str = "Pillar.prefab.json";

#[test]
#[ignore = "GPU 和独立项目副本，需要 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn placement_from_card_and_drag_in_scene() {
    let source = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let temp = Scratch::new();
        let root = temp.0.join("放置");
        let mut state = EditorState::load(&source, false).unwrap();
        state.save_project_as(&root).unwrap();
        let mut app = EditorApp::new(state, Default::default());
        app.content_open = Some(true);
        app.asset_query = "pillar".into();
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        let disk = || {
            [
                "project.xgc",
                "scenes/showcase.json",
                "Prefabs/Pillar.prefab.json",
            ]
            .map(|p| fs::read(root.join(p)).unwrap())
        };
        let files = disk();
        let before = app.state.world().world_data();
        let selection = app.state.selected();
        frame(&mut app, vec![], None);
        let (screen, rect) = frame(&mut app, vec![], Some(&shot("start")));
        let card = text(&screen, CARD);
        let view = app.orbit.view(app.viewport.as_ref().unwrap().size);
        let cursor =
            project(view.0, [1.12, 0., 2.86], rect.size().into()).unwrap() + rect.min.to_vec2();
        assert!(rect.contains(cursor), "{cursor:?} {rect:?}");
        frame(&mut app, vec![PointerMoved(card)], None);
        frame(&mut app, vec![pointer(card, true)], None);
        frame(
            &mut app,
            vec![PointerMoved(card - egui::vec2(0., 16.))],
            None,
        );
        frame(&mut app, vec![PointerMoved(cursor)], None);
        frame(&mut app, vec![], Some(&shot("drag")));
        assert_eq!(before, app.state.world().world_data());
        frame(&mut app, vec![pointer(cursor, false)], None);
        assert_eq!(
            app.state.world().len(),
            before.entities.len() + 3,
            "拖入 Scene 应一次放置三个成员 {:?}",
            app.status
        );
        let root_id = app.state.selected().unwrap();
        let world = app.state.world();
        assert!(
            world
                .get::<PrefabInstance>(world.key(root_id).unwrap())
                .unwrap()
                .root
        );
        let pos = app.state.entity_position(root_id).unwrap();
        eprintln!("{width} drop={cursor:?} root={root_id} position={pos:?}");
        assert_eq!([pos[0], pos[2]], [1., 3.]);
        assert!((pos[1] - 0.5).abs() < 0.002, "底面应与地面相接 {pos:?}");
        let placed = world.world_data();
        press(width, &mut frame, &mut app, "Undo", Some(&shot("placed")));
        assert_eq!(app.state.world().world_data().entities, before.entities);
        assert!(!app.state.can_undo());
        press(width, &mut frame, &mut app, "Redo", None);
        assert_eq!(app.state.world().world_data().entities, placed.entities);
        press(width, &mut frame, &mut app, "Save", None);
        let saved = disk();
        assert_eq!(saved[2], files[2]);
        let reopened = EditorState::open(&root).unwrap();
        assert_eq!(reopened.entity_position(root_id), Some(pos));
        assert_eq!(reopened.world().len(), placed.entities.len());
        let baseline = app.state.world().world_data();
        let original = app.state.selected();
        press(width, &mut frame, &mut app, CARD, None);
        press(width, &mut frame, &mut app, "Place", Some(&shot("card")));
        let target = cursor - egui::vec2(110., 25.);
        let (_, canvas) = frame(&mut app, vec![PointerMoved(target)], Some(&shot("hover")));
        assert_eq!(rect, canvas);
        frame(&mut app, vec![key(egui::Key::Escape)], None);
        frame(&mut app, vec![], Some(&shot("cancel")));
        assert_eq!(disk(), saved);
        assert_eq!(app.state.world().world_data(), baseline);
        assert_eq!(app.state.selected(), original);
        assert!(!app.state.is_dirty());
        assert_ne!(Some(root_id), selection);
        press(width, &mut frame, &mut app, "Place", None);
        frame(&mut app, vec![PointerMoved(target)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(target, down)], None);
        }
        assert_eq!(app.state.world().len(), placed.entities.len() + 3);
        assert_ne!(app.state.selected(), original);
        assert!(app.state.undo().unwrap());
        assert_eq!(app.state.world().world_data().entities, baseline.entities);
    }
}

fn isolated() -> (Scratch, EditorApp<'static>) {
    let source = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let temp = Scratch::new();
    let mut state = EditorState::load(&source, false).unwrap();
    state.save_project_as(temp.0.join("stage")).unwrap();
    let mut app = EditorApp::new(state, Default::default());
    app.content_open = Some(true);
    app.asset_query = "pillar".into();
    (temp, app)
}

#[test]
#[ignore = "GPU 与 XGC_SAVE_PROJECT"]
fn placement_right_drag_never_commits() {
    let (_temp, mut app) = isolated();
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    frame(&mut app, vec![], None);
    let (screen, view) = frame(&mut app, vec![], None);
    let card = text(&screen, CARD);
    let target = view.center() + egui::vec2(40., 64.);
    let before = app.state.world().len();
    frame(&mut app, vec![PointerMoved(card)], None);
    frame(
        &mut app,
        vec![super::instances::secondary(card, true)],
        None,
    );
    frame(
        &mut app,
        vec![PointerMoved(card - egui::vec2(0., 16.))],
        None,
    );
    frame(&mut app, vec![PointerMoved(target)], None);
    frame(
        &mut app,
        vec![super::instances::secondary(target, false)],
        None,
    );
    assert_eq!(app.state.world().len(), before, "右键拖动不能生成预制体");
    assert!(app.placement.is_none());
}

#[test]
#[ignore = "GPU 与 XGC_SAVE_PROJECT"]
fn placement_cancel_drag_immediately_clears_and_drop_outside_does_nothing() {
    let (temp, mut app) = isolated();
    let read = || fs::read(temp.0.join("stage/project.xgc")).unwrap();
    let disk = read();
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    frame(&mut app, vec![], None);
    let (screen, view) = frame(&mut app, vec![], None);
    let card = text(&screen, CARD);
    let target = view.center() + egui::vec2(40., 64.);
    let before = app.state.world().world_data();
    for cancel in [false, true] {
        frame(&mut app, vec![PointerMoved(card)], None);
        frame(&mut app, vec![pointer(card, true)], None);
        frame(
            &mut app,
            vec![PointerMoved(card - egui::vec2(0., 16.))],
            None,
        );
        frame(&mut app, vec![PointerMoved(target)], None);
        assert!(app.placement.is_some());
        let end = if cancel {
            frame(&mut app, vec![key(egui::Key::Escape)], None);
            assert!(app.placement.is_none(), "拖动中已按 Esc 却仍显示放置模式");
            target
        } else {
            let other = card + egui::vec2(200., 0.);
            frame(&mut app, vec![PointerMoved(other)], None);
            other
        };
        frame(&mut app, vec![pointer(end, false)], None);
        assert!(app.placement.is_none());
        assert_eq!(before, app.state.world().world_data());
        assert_eq!(read(), disk);
        assert!(!app.state.can_undo());
    }
}

#[test]
#[ignore = "GPU 与 XGC_SAVE_PROJECT"]
fn placement_changed_source_requires_new_preview() {
    let (temp, mut app) = isolated();
    let root = temp.0.join("stage");
    let path = root.join("Prefabs/Pillar.prefab.json");
    let original = fs::read_to_string(&path).unwrap();
    let manifest = fs::read(root.join("project.xgc")).unwrap();
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    let before = app.state.world().world_data();
    press(1280, &mut frame, &mut app, CARD, None);
    press(1280, &mut frame, &mut app, "Place", None);
    let (_, view) = frame(&mut app, vec![], None);
    let target = view.center() + egui::vec2(40., 64.);
    frame(&mut app, vec![PointerMoved(target)], None);
    assert!(app.placement.is_some());
    let changed = original.replace("Middle", "中段");
    assert_ne!(original, changed);
    fs::write(&path, &changed).unwrap();
    for down in [true, false] {
        frame(&mut app, vec![pointer(target, down)], None);
    }
    assert_eq!(app.state.world().world_data(), before);
    assert_eq!(fs::read(root.join("project.xgc")).unwrap(), manifest);
    assert!(!app.state.can_undo());
    assert_eq!(
        app.status.as_deref(),
        Some("Prefab changed. Start placement again.")
    );
    press(1280, &mut frame, &mut app, "Place", None);
    frame(&mut app, vec![PointerMoved(target)], None);
    for down in [true, false] {
        frame(&mut app, vec![pointer(target, down)], None);
    }
    assert_eq!(app.state.world().len(), before.entities.len() + 3);
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
}
