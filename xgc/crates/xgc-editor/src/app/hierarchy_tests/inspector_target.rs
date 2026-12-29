//! 锁定面板和层级选择可以指向不同对象。所有写入都应命中面板标明的对象。
use super::{
    egui, key, projects::panels::arrange, text, unsaved::click, visible_text, EditorState,
    EntityId, HierarchyUi, Parent,
};
use crate::app::first_frame_tests::static_project;
use xgc_world::{GlobalTransform, Transform, Velocity};

fn id(n: u64) -> EntityId {
    EntityId::from_raw(n)
}

fn remove(ui: &mut HierarchyUi<'_>, name: &str) {
    ui.app.field_query = name.split('.').next_back().unwrap().into();
    ui.frame(vec![]);
    let row = text(&ui.frame(vec![]), name);
    let pos = egui::pos2(ui.width as f32 - 28., row.y);
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    ui.click(pos);
    ui.frame(vec![]);
}

fn position(state: &EditorState, n: u64) -> [f32; 3] {
    let w = state.world();
    w.get::<GlobalTransform>(w.key(id(n)).unwrap())
        .unwrap()
        .position
}

#[test]
fn inspector_target_remove_parent_does_not_teleport_on_reopen() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#14");
    let original = ui.app.state.world().world_data();
    let before = [14, 15].map(|n| position(&ui.app.state, n));
    remove(&mut ui, "core.parent");
    let world = ui.app.state.world();
    assert!(!world.has::<Parent>(world.key(id(14)).unwrap()));
    assert_eq!(
        world
            .get::<Transform>(world.key(id(14)).unwrap())
            .unwrap()
            .position,
        before[0]
    );
    assert!(ui.app.state.undo().unwrap());
    assert!(ui.app.state.world().world_data() == original);
    assert!(ui.app.state.redo().unwrap());
    click(&mut ui, "Save");
    let state = EditorState::open(&tmp.0).unwrap();
    assert_eq!([14, 15].map(|n| position(&state, n)), before);
}

#[test]
fn inspector_target_linked_member_cannot_be_detached_or_stripped_of_its_source() {
    for name in ["core.parent", "prefab.instance"] {
        let tmp = static_project();
        let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
        click(&mut ui, "#23");
        let before = ui.app.state.world().world_data();
        remove(&mut ui, name);
        assert!(ui.app.state.world().world_data() == before, "{name}");
        assert!(!ui.app.state.can_undo());
    }
}

#[test]
fn inspector_target_component_search_cannot_create_invalid_links() {
    for name in ["core.parent", "prefab.instance"] {
        let tmp = static_project();
        let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
        click(&mut ui, "#13");
        let before = ui.app.state.world().world_data();
        click(&mut ui, "Add Component");
        ui.frame(vec![]);
        ui.frame(vec![egui::Event::Text(name.into())]);
        ui.frame(vec![key(egui::Key::Enter)]);
        assert!(ui.app.state.world().world_data() == before, "{name}");
        assert!(!ui.app.state.can_undo());
    }
}

#[test]
fn inspector_target_pinned_edits_never_follow_hierarchy_and_undo_once() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#14");
    click(&mut ui, "Lock");
    click(&mut ui, "#13");
    let out = ui.frame(vec![]);
    text(&out, "Unlock");
    text(&out, "Entity 14");
    text(&out, "Platform #13");
    assert_eq!(ui.app.state.selected(), Some(id(13)));
    click(&mut ui, "Add Component");
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Text("core.velocity".into())]);
    ui.frame(vec![key(egui::Key::Enter)]);
    let w = ui.app.state.world();
    assert!(w.has::<Velocity>(w.key(id(14)).unwrap()));
    assert!(!w.has::<Velocity>(w.key(id(13)).unwrap()));
    assert_eq!(ui.app.state.selected(), Some(id(13)));
    click(&mut ui, "Undo");
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Unlock");
    text(&ui.frame(vec![]), "Entity 13");
}

#[test]
fn inspector_target_pinned_survives_panel_close_and_never_retargets_after_delete() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    click(&mut ui, "#15");
    click(&mut ui, "Lock");
    arrange(&mut ui, "Inspector", "Close");
    click(&mut ui, "#22");
    arrange(&mut ui, "Inspector", "Bottom");
    text(&ui.frame(vec![]), "Entity 15");
    click(&mut ui, "#15");
    click(&mut ui, "Delete");
    click(&mut ui, "#13");
    let out = ui.frame(vec![]);
    text(&out, "Missing object #15");
    assert!(visible_text(&out, "Add Component").is_none());
    click(&mut ui, "Undo");
    text(&ui.frame(vec![]), "Entity 15");
    click(&mut ui, "Unlock");
    text(&ui.frame(vec![]), "Entity 13");
}

#[test]
fn inspector_target_runtime_and_edit_locks_do_not_leak_across_scene_switches() {
    let (tmp, mut ui) =
        super::play_diagnostics::editor("function update(ctx) load_scene(ctx,'empty.json') end");
    let mut target = xgc_world::World::new();
    target.reserve_entity_ids(1);
    let k = target.spawn((super::name("Runtime only"), Transform::default()));
    assert_eq!(target.entity(k), Some(id(1)));
    xgc_store::save_world(&tmp.0.join("empty.json"), &target.world_data()).unwrap();
    click(&mut ui, "#1");
    click(&mut ui, "Lock");
    click(&mut ui, "Play");
    click(&mut ui, "Pause");
    let out = ui.frame(vec![]);
    text(&out, "Runtime");
    text(&out, "Lock");
    click(&mut ui, "Lock");
    let start = ui.app.state.play_scene_generation();
    for _ in 0..2 {
        click(&mut ui, "Step");
    }
    assert_ne!(ui.app.state.play_scene_generation(), start);
    let out = ui.frame(vec![]);
    assert!(visible_text(&out, "Unlock").is_none());
    assert!(visible_text(&out, "Entity 1").is_none());
    click(&mut ui, "Stop");
    let out = ui.frame(vec![]);
    text(&out, "Entity 1");
    text(&out, "Unlock");
    assert!(visible_text(&out, "Runtime").is_none());
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn inspector_target_detaching_while_pinned_uses_its_own_parent_not_the_selected_parent() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#14");
    click(&mut ui, "Lock");
    click(&mut ui, "#15");
    let initial = position(&ui.app.state, 14);
    remove(&mut ui, "core.parent");
    let w = ui.app.state.world();
    assert!(!w.has::<Parent>(w.key(id(14)).unwrap()));
    assert_eq!(
        w.get::<Parent>(w.key(id(15)).unwrap()).unwrap().entity,
        id(14)
    );
    assert_eq!(position(&ui.app.state, 14), initial);
    assert_eq!(ui.app.state.selected(), Some(id(15)));
    assert!(ui.app.state.undo().unwrap());
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn inspector_target_edit_scene_change_forgets_the_lock() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#14");
    click(&mut ui, "Lock");
    click(&mut ui, "empty");
    let out = ui.frame(vec![]);
    assert!(visible_text(&out, "Unlock").is_none());
    assert!(visible_text(&out, "Entity 14").is_none());
    assert!(!ui.app.state.is_dirty());
}

#[test]
#[ignore = "需要 GPU 和已准备的 XGC_SAVE_PROJECT，只修改内存，截图写入 XGC_WINDOWS_OUTPUT"]
fn inspector_target_at_three_widths() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let mut frame = frames_at(width, height, Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        frame(&mut app, vec![], None);
        for label in ["#14", "Lock", "#22"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (screen, _) = frame(&mut app, vec![], Some(&shot("locked")));
        text(&screen, "Entity 14");
        text(&screen, "Unlock");
        text(&screen, "Apply #22");
        text(&screen, "Revert #22");
        assert_eq!(app.state.selected(), Some(id(22)));
        press(width, &mut frame, &mut app, "Add Component", None);
        frame(&mut app, vec![], None);
        frame(
            &mut app,
            vec![egui::Event::Text("core.velocity".into())],
            None,
        );
        frame(&mut app, vec![], Some(&shot("adding")));
        frame(&mut app, vec![key(egui::Key::Enter)], None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("added")));
        text(&screen, "core.velocity");
        let w = app.state.world();
        assert!(w.has::<Velocity>(w.key(id(14)).unwrap()));
        assert!(!w.has::<Velocity>(w.key(id(22)).unwrap()));
        press(width, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == before);
        press(width, &mut frame, &mut app, "Select", None);
        assert_eq!(app.state.selected(), Some(id(14)));
        press(width, &mut frame, &mut app, "#22", None);
        press(width, &mut frame, &mut app, "Unlock", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("follows")));
        text(&screen, "Entity 22");
        assert!(!app.state.is_dirty());
        drop(app);
        let tmp = static_project();
        let mut app = EditorApp::new(EditorState::open(&tmp.0).unwrap(), Default::default());
        let mut frame = frames_at(width, height, Instant::now);
        frame(&mut app, vec![], None);
        for label in ["#15", "Lock", "Play", "Pause", "#13", "Lock", "#14"] {
            press(width, &mut frame, &mut app, label, None);
        }
        assert!(app.state.is_paused());
        let (screen, _) = frame(&mut app, vec![], Some(&shot("runtime")));
        text(&screen, "Runtime");
        text(&screen, "Entity 13");
        press(width, &mut frame, &mut app, "Stop", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("stopped")));
        text(&screen, "Entity 15");
        text(&screen, "Unlock");
        press(width, &mut frame, &mut app, "Delete", None);
        press(width, &mut frame, &mut app, "#13", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("missing")));
        text(&screen, "Missing object #15");
        press(width, &mut frame, &mut app, "Undo", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("recovered")));
        text(&screen, "Entity 15");
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn inspector_target_pinned_different_prefab_identifies_toolbar_object() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#14");
    click(&mut ui, "Lock");
    click(&mut ui, "#22");
    let out = ui.frame(vec![]);
    text(&out, "Entity 14");
    text(&out, "Revert #22");
    text(&out, "Apply #22");
    click(&mut ui, "Parent");
    let out = ui.frame(vec![]);
    assert_eq!(ui.app.state.selected(), Some(id(13)));
    text(&out, "Entity 14");
    assert!(visible_text(&out, "Revert #22").is_none());
    assert!(!ui.app.state.can_undo());
}
