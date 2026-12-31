//! 多选的字段读写要覆盖全部目标，不能把第一项的整条向量复制给其余对象。
use super::{
    egui, key, text, unsaved::click, visible_text, EditorState, EntityId, HierarchyUi, Parent,
    World,
};
use crate::fixtures::static_project;
use xgc_world::{GlobalTransform, Transform};
fn id(n: u64) -> EntityId {
    EntityId::from_raw(n)
}
fn local(state: &EditorState, n: u64) -> [f32; 3] {
    let world = state.world();
    world
        .get::<Transform>(world.key(id(n)).unwrap())
        .unwrap()
        .position
}
fn global(state: &EditorState, n: u64) -> [f32; 3] {
    let world = state.world();
    world
        .get::<GlobalTransform>(world.key(id(n)).unwrap())
        .unwrap()
        .position
}
fn group(ui: &mut HierarchyUi<'_>, a: u64, b: u64) {
    click(ui, &format!("#{a}"));
    super::parenting::extend(ui, &format!("#{b}"), false);
    text(&ui.frame(vec![]), "2 selected");
}
#[test]
fn inspector_mixed_parent_and_child_take_source_once_then_undo_and_reopen() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    group(&mut ui, 13, 14);
    let original = ui.app.state.world().world_data();
    let source = local(&ui.app.state, 13);
    let leaf = local(&ui.app.state, 15);
    text(&ui.frame(vec![]), "Mixed");
    click(&mut ui, "position (m)");
    click(&mut ui, "Use #13");
    let test = |state: &EditorState| {
        assert_eq!(local(state, 13), source);
        assert_eq!(local(state, 14), source);
        assert_eq!(local(state, 15), leaf);
        let poses = [13, 14, 15].map(|n| {
            let w = state.world();
            let t = w.get::<Transform>(w.key(id(n)).unwrap()).unwrap();
            *t
        });
        let a = GlobalTransform::from_local(&poses[0]);
        let b = GlobalTransform::compose(&a, &poses[1]);
        assert_eq!(global(state, 14), b.position);
        assert_eq!(
            global(state, 15),
            GlobalTransform::compose(&b, &poses[2]).position
        );
    };
    test(&ui.app.state);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original);
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    test(&EditorState::open(&tmp.0).unwrap());
}

#[test]
fn inspector_mixed_reset_obeys_schema_and_keeps_undo_on_no_op() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    group(&mut ui, 13, 14);
    let before = ui.app.state.world().world_data();
    let child = local(&ui.app.state, 15);
    click(&mut ui, "position (m)");
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Reset Field");
    for n in [13, 14] {
        assert_eq!(local(&ui.app.state, n), [0.; 3]);
        assert_eq!(global(&ui.app.state, n), [0.; 3]);
    }
    assert_eq!(local(&ui.app.state, 15), child);
    click(&mut ui, "Reset Field");
    click(&mut ui, "Undo");
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn inspector_mixed_single_field_reset_respects_pin_and_no_derived_write() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#14");
    click(&mut ui, "Lock");
    click(&mut ui, "#22");
    let original = ui.app.state.world().world_data();
    let selected = local(&ui.app.state, 22);
    ui.app.field_query = "core.transform".into();
    click(&mut ui, "position (m)");
    click(&mut ui, "Reset Field");
    assert_eq!(local(&ui.app.state, 14), [0.; 3]);
    assert_eq!(local(&ui.app.state, 22), selected);
    assert_eq!(global(&ui.app.state, 14), global(&ui.app.state, 13));
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original);
    ui.app.field_query = "global_transform".into();
    click(&mut ui, "position (m)");
    assert!(visible_text(&ui.frame(vec![]), "Reset Field").is_none());
}

#[test]
fn inspector_mixed_keyboard_adjusts_one_axis_and_keeps_other_coordinates() {
    let mut w = World::new();
    let mut object = |label: &str, position| {
        let t = Transform {
            position,
            ..Default::default()
        };
        let key = w.spawn((super::name(label), t, GlobalTransform::from_local(&t)));
        w.entity(key).unwrap().raw()
    };
    let a = object("Box", [7., 11., 22.]);
    let b = object("Other", [9., 33., 44.]);
    let mut ui = HierarchyUi::new(w, 1280);
    group(&mut ui, a, b);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "position (m)");
    click(&mut ui, "7.00");
    ui.frame(vec![key(egui::Key::ArrowUp)]);
    ui.frame(vec![key(egui::Key::Enter)]);
    let x = local(&ui.app.state, a)[0];
    assert!(x > 7.);
    assert_eq!(local(&ui.app.state, a), [x, 11., 22.]);
    assert_eq!(local(&ui.app.state, b), [x, 33., 44.]);
    assert!(ui.app.state.undo().unwrap());
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn inspector_mixed_cycle_cannot_partially_reset_local_values() {
    let mut w = World::new();
    let t = Transform {
        position: [1., 2., 3.],
        ..Default::default()
    };
    let a = w.spawn((
        super::name("A"),
        t,
        GlobalTransform::from_local(&t),
        Parent::default(),
    ));
    let b = w.spawn((
        super::name("B"),
        t,
        GlobalTransform::from_local(&t),
        Parent {
            entity: w.entity(a).unwrap(),
        },
    ));
    w.get_mut::<Parent>(a).unwrap().entity = w.entity(b).unwrap();
    let ids = [a, b].map(|k| w.entity(k).unwrap().raw());
    let mut ui = HierarchyUi::new(w, 1280);
    group(&mut ui, ids[0], ids[1]);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "position (m)");
    click(&mut ui, "Reset Field");
    assert!(ui.app.state.world().world_data() == before);
    assert!(!ui.app.state.can_undo());
    assert!(ui
        .app
        .status
        .as_deref()
        .is_some_and(|s| s.to_lowercase().contains("cycle")));
}

#[test]
#[ignore = "需要 GPU 和 XGC_SAVE_PROJECT，仅读取原工程，截图写入 XGC_WINDOWS_OUTPUT"]
fn inspector_mixed_at_three_widths() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let original = app.state.world().world_data();
        let mut frame = frames_at(width, height, Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        frame(&mut app, vec![], None);
        press(width, &mut frame, &mut app, "#13", None);
        let pos = text(&frame(&mut app, vec![], None).0, "#14");
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers {
                        ctrl: true,
                        command: true,
                        ..Default::default()
                    },
                }],
                None,
            );
        }
        let (screen, _) = frame(&mut app, vec![], Some(&shot("common")));
        text(&screen, "Mixed");
        assert!(!app.state.can_undo());
        press(width, &mut frame, &mut app, "position (m)", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Use #14",
            Some(&shot("compare")),
        );
        let (screen, _) = frame(&mut app, vec![], Some(&shot("same")));
        assert!(visible_text(&screen, "Use #14").is_none());
        assert_eq!(local(&app.state, 13), local(&app.state, 14));
        press(width, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == original);
        press(width, &mut frame, &mut app, "Reset Field", None);
        frame(&mut app, vec![], Some(&shot("zero")));
        assert_eq!(global(&app.state, 14), [0.; 3]);
        press(width, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == original);
        press(
            width,
            &mut frame,
            &mut app,
            "Search common properties",
            None,
        );
        frame(&mut app, vec![egui::Event::Text("core.name".into())], None);
        press(width, &mut frame, &mut app, "value", None);
        press(width, &mut frame, &mut app, "Use #13", Some(&shot("names")));
        let name = |state: &EditorState, n| {
            state
                .entity_row(id(n), state.world().key(id(n)).unwrap())
                .name
        };
        assert_eq!(name(&app.state, 14), "Platform");
        press(width, &mut frame, &mut app, "Undo", None);
        assert_eq!(name(&app.state, 14), "Platform.Mid");
        press(width, &mut frame, &mut app, "#14", None);
        press(width, &mut frame, &mut app, "position (m)", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Reset Field",
            Some(&shot("single")),
        );
        assert_eq!(global(&app.state, 13), global(&app.state, 14));
        press(width, &mut frame, &mut app, "Undo", None);
        frame(&mut app, vec![], Some(&shot("returned")));
        assert!(!app.state.is_dirty());
        assert!(app.state.world().world_data() == original);
    }
}

#[test]
fn inspector_mixed_partial_component_search_and_inherited_sources_stay_read_only() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    group(&mut ui, 14, 22);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("prefab.instance".into())]);
    text(&ui.frame(vec![]), "No matching common properties");
    assert!(ui.app.state.world().world_data() == before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
fn inspector_mixed_one_drag_is_one_undo_and_never_swallows_the_previous_edit() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    group(&mut ui, 13, 14);
    click(&mut ui, "position (m)");
    let start = ui.app.state.world().world_data();
    click(&mut ui, "Use #13");
    let previous = ui.app.state.world().world_data();
    let from = text(&ui.frame(vec![]), "-5.00");
    ui.frame(vec![egui::Event::PointerMoved(from)]);
    ui.button(from, true);
    for i in 1..=6 {
        ui.frame(vec![egui::Event::PointerMoved(
            from + egui::vec2(9. * i as f32, 0.),
        )]);
    }
    ui.button(from + egui::vec2(54., 0.), false);
    let end = ui.app.state.world().world_data();
    assert!(previous != end);
    click(&mut ui, "Undo");
    assert!(
        ui.app.state.world().world_data() == previous,
        "一次拖动产生多步历史"
    );
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == start);
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Redo");
    click(&mut ui, "Redo");
    assert!(ui.app.state.world().world_data() == end);
}

#[test]
fn inspector_mixed_single_object_drag_also_preserves_the_save_point() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#13");
    let original = ui.app.state.world().world_data();
    let from = text(&ui.frame(vec![]), "-5.00");
    ui.frame(vec![egui::Event::PointerMoved(from)]);
    ui.button(from, true);
    for i in 1..=5 {
        ui.frame(vec![egui::Event::PointerMoved(
            from + egui::vec2(11. * i as f32, 0.),
        )]);
    }
    ui.button(from + egui::vec2(55., 0.), false);
    assert!(ui.app.state.world().world_data() != original);
    click(&mut ui, "Undo");
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    assert!(ui.app.state.world().world_data() == original);
}
#[test]
fn inspector_mixed_world_positions_show_native_coordinate_precision() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    group(&mut ui, 13, 14);
    click(&mut ui, "position (m)");
    text(&ui.frame(vec![]), "[0, 1.05, 0]");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn inspector_mixed_builtin_details_use_english() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#14");
    click(&mut ui, "position (m)");
    let screen = ui.frame(vec![]);
    text(&screen, "Position relative to the parent");
    assert!(visible_text(&screen, "相对父节点的平移").is_none());
    assert!(!ui.app.state.is_dirty());
}

fn drag_across_history_restore(multiple: bool) {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    if multiple {
        group(&mut ui, 13, 14);
        click(&mut ui, "position (m)");
    } else {
        click(&mut ui, "#13");
    }
    let before = ui.app.state.world().world_data();
    let from = text(&ui.frame(vec![]), "-5.00");
    ui.frame(vec![egui::Event::PointerMoved(from)]);
    ui.button(from, true);
    for x in [11., 22., 33.] {
        ui.frame(vec![egui::Event::PointerMoved(from + egui::vec2(x, 0.))]);
    }
    let first = ui.app.state.world().world_data();
    assert!(before != first);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(ui.app.state.redo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), first);
    // 鼠标尚未抬起，历史已切换。剩余消息不得重写刚恢复的值。
    let end = from + egui::vec2(88., 0.);
    ui.frame(vec![egui::Event::PointerMoved(end)]);
    ui.button(end, false);
    assert!(
        ui.app.state.world().world_data() == first,
        "旧拖动穿过撤销和重做"
    );
    assert!(ui.app.state.undo().unwrap());
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn property_session_single_drag_expires_on_history_restore() {
    drag_across_history_restore(false);
}

#[test]
fn property_session_group_drag_expires_on_history_restore() {
    drag_across_history_restore(true);
}
