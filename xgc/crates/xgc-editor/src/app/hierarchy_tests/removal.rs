//! 旧实现只在根带预制体标记时删除后代，普通对象会留下悬空父级。
use super::{
    egui, key, text, unsaved::click, visible_text, EditorState, EntityId, HierarchyUi, Parent,
    World,
};
use crate::app::first_frame_tests::static_project;

fn membership(state: &EditorState, branch: &[u64], exists: bool) {
    let w = state.world();
    for &n in branch {
        assert_eq!(w.key(EntityId::from_raw(n)).is_some(), exists, "#{n}");
    }
    w.for_each::<Parent>(|_, p| assert!(w.key(p.entity).is_some(), "悬空父级 #{}", p.entity));
}

#[test]
fn hierarchy_removal_plain_parent_and_prefab_round_trip_with_one_undo() {
    for branch in [[13, 14, 15], [22, 23, 24]] {
        let tmp = static_project();
        let mut state = EditorState::open(&tmp.0).unwrap();
        let snapshot = state.world().world_data();
        state.select(Some(EntityId::from_raw(branch[0])));
        state.delete_selected().unwrap();
        membership(&state, &branch, false);
        assert!(state.selected().is_none() && state.is_dirty());
        assert!(state.undo().unwrap() && !state.can_undo());
        assert_eq!(state.world().world_data(), snapshot);
        assert!(state.redo().unwrap());
        state.save().unwrap();
        membership(&EditorState::open(&tmp.0).unwrap(), &branch, false);
    }
}

#[test]
fn hierarchy_removal_preview_includes_filtered_descendants_and_cancel_keeps_bytes() {
    let tmp = static_project();
    let scene = tmp.0.join("showcase.json");
    let before = std::fs::read(&scene).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.app.object_query = "#13".into();
    // 查询框也显示 #13，按行名称命中实际对象。
    click(&mut ui, "Platform");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(13)));
    assert!(visible_text(&ui.frame(vec![]), "#15").is_none());
    click(&mut ui, "Delete");
    membership(&ui.app.state, &[13, 14, 15], true);
    let review = ui.frame(vec![]);
    text(&review, "Delete 3 objects?");
    text(&review, "#15  Platform.Top");
    click(&mut ui, "Cancel");
    assert_eq!(ui.app.object_query, "#13");
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    assert_eq!(std::fs::read(&scene).unwrap(), before);
    ui.frame(vec![key(egui::Key::Delete)]);
    click(&mut ui, "Delete Branch");
    membership(&ui.app.state, &[13, 14, 15], false);
    membership(&ui.app.state, &[22, 23, 24], true);
    assert_eq!(std::fs::read(&scene).unwrap(), before);
    click(&mut ui, "Undo");
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    membership(&ui.app.state, &[13, 14, 15], true);
}

#[test]
fn hierarchy_removal_preview_expires_when_selection_or_descendants_change() {
    use xgc_reflect::{Component, Value};
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#13");
    click(&mut ui, "Delete");
    text(&ui.frame(vec![]), "Delete Branch");
    ui.app.state.select(Some(EntityId::from_raw(22)));
    assert!(visible_text(&ui.frame(vec![]), "Delete Branch").is_none());
    membership(&ui.app.state, &[13, 14, 15, 22, 23, 24], true);
    click(&mut ui, "#13");
    click(&mut ui, "Delete");
    let pos = text(&ui.frame(vec![]), "Delete Branch");
    ui.app
        .state
        .edit_field(
            EntityId::from_raw(15),
            Parent::ID.0,
            "entity",
            Value::Entity(22),
        )
        .unwrap();
    ui.click(pos);
    membership(&ui.app.state, &[13, 14, 15, 22, 23, 24], true);
    assert!(ui.app.state.undo().unwrap() && !ui.app.state.can_undo());
}

#[test]
fn hierarchy_removal_closed_tree_reopens_and_esc_abandons_review() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#22");
    super::projects::panels::arrange(&mut ui, "Hierarchy", "Close");
    click(&mut ui, "Delete");
    let review = ui.frame(vec![]);
    text(&review, "#24  Top");
    text(&review, "Delete Branch");
    ui.frame(vec![key(egui::Key::Escape)]);
    assert!(visible_text(&ui.frame(vec![]), "Delete Branch").is_none());
    membership(&ui.app.state, &[22, 23, 24], true);
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(22)));
    assert!(!ui.app.state.can_undo());
}

#[test]
fn hierarchy_removal_rejects_existing_cycle_without_erasing_neighbors() {
    let mut world = World::new();
    let a = world.spawn((Parent::default(),));
    let id = world.entity(a).unwrap();
    let b = world.spawn((Parent { entity: id },));
    let second = world.entity(b).unwrap();
    world.get_mut::<Parent>(a).unwrap().entity = second;
    world.spawn(());
    let mut state = EditorState::new(world);
    state.select(Some(id));
    let before = state.world().world_data();
    let problem = state.delete_selected().unwrap_err();
    assert!(problem.contains("cycle"), "{problem}");
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}
#[test]
#[ignore = "需要 GPU 和已准备的 XGC_SAVE_PROJECT，只修改内存，截图写入 XGC_WINDOWS_OUTPUT"]
fn hierarchy_removal_at_three_widths() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let mut frame = frames_at(width, height, Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        let before = app.state.world().world_data();
        frame(&mut app, vec![], None);
        press(width, &mut frame, &mut app, "#13", None);
        press(width, &mut frame, &mut app, "Delete", None);
        let (review, _) = frame(&mut app, vec![], Some(&shot("review")));
        text(&review, "#15  Platform.Top");
        press(width, &mut frame, &mut app, "Cancel", None);
        frame(&mut app, vec![], Some(&shot("cancel")));
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
        press(width, &mut frame, &mut app, "Delete", None);
        press(width, &mut frame, &mut app, "Delete Branch", None);
        frame(&mut app, vec![], Some(&shot("removed")));
        membership(&app.state, &[13, 14, 15], false);
        membership(&app.state, &[22, 23, 24], true);
        press(width, &mut frame, &mut app, "Undo", None);
        frame(&mut app, vec![], Some(&shot("restored")));
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

#[test]
fn hierarchy_removal_review_identifies_bottom_dock_target_before_confirmation() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#13");
    super::projects::panels::arrange(&mut ui, "Hierarchy", "Bottom");
    click(&mut ui, "Delete");
    let out = ui.frame(vec![]);
    let confirm = text(&out, "Delete Branch");
    let target = text(&out, "#13  Platform");
    assert!(target.y > 400. && confirm.y > 400.);
    click(&mut ui, "Cancel");
    assert!(ui.app.windows.visible(crate::app::windows::Tab::Hierarchy));
    assert!(!ui.app.state.can_undo());
}

#[test]
fn hierarchy_removal_review_scroll_reaches_the_last_hidden_child() {
    let mut world = World::new();
    let root = world.spawn((super::name("Branch"),));
    let id = world.entity(root).unwrap();
    let mut last = id;
    for n in 0..400 {
        let key = world.spawn((super::name(&format!("Child {n}")), Parent { entity: id }));
        last = world.entity(key).unwrap();
    }
    let mut ui = HierarchyUi::new(world, 1280);
    click(&mut ui, "Branch");
    click(&mut ui, "Delete");
    text(&ui.frame(vec![]), "Delete 401 objects?");
    ui.scroll_to(&format!("#{last}  Child 399"), -4000.);
    click(&mut ui, "Cancel");
    assert_eq!(ui.app.state.world().len(), 401);
    assert!(!ui.app.state.can_undo());
}
