//! 用真实指针拖动层级，核对跨父级移动的世界姿态、预制体关系和撤销边界。
use super::{egui, text, unsaved::click, EditorState, EntityId, HierarchyUi, Parent, World};
use crate::app::first_frame_tests::static_project;
use xgc_world::{GlobalTransform, PrefabInstance, Transform};

fn drag(ui: &mut HierarchyUi<'_>, from: &str, to: &str) {
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    let p = text(&screen, from);
    let end = text(&screen, to);
    ui.frame(vec![egui::Event::PointerMoved(p)]);
    ui.button(p, true);
    for i in 1..=6 {
        ui.frame(vec![egui::Event::PointerMoved(
            p + (end - p) * (i as f32 / 6.),
        )]);
    }
    ui.button(end, false);
    ui.frame(vec![]);
}
fn id(n: u64) -> EntityId {
    EntityId::from_raw(n)
}
fn parent(w: &World, n: u64) -> Option<EntityId> {
    w.get::<Parent>(w.key(id(n))?).map(|p| p.entity)
}
fn pose(w: &World, n: u64) -> GlobalTransform {
    let k = w.key(id(n)).unwrap();
    let local = w.get::<Transform>(k).unwrap();
    match parent(w, n) {
        None => GlobalTransform::from_local(local),
        Some(p) => GlobalTransform::compose(&pose(w, p.raw()), local),
    }
}
fn same(a: GlobalTransform, b: GlobalTransform) {
    for (x, y) in a
        .position
        .into_iter()
        .chain(a.rotation)
        .chain(a.scale)
        .zip(b.position.into_iter().chain(b.rotation).chain(b.scale))
    {
        assert!((x - y).abs() < 0.0001, "{a:?} / {b:?}");
    }
}
#[test]
fn hierarchy_reparent_prefab_branch_uses_local_chain_and_round_trips() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let before = ui.app.state.world();
    let expected = [22, 23, 24].map(|n| pose(before, n));
    let links = [22, 23, 24].map(|n| {
        before
            .get::<PrefabInstance>(before.key(id(n)).unwrap())
            .unwrap()
            .clone()
    });
    let check = |w: &World| {
        assert_eq!(parent(w, 22), Some(id(14)));
        for (i, n) in [22, 23, 24].into_iter().enumerate() {
            let k = w.key(id(n)).unwrap();
            same(pose(w, n), expected[i]);
            same(*w.get::<GlobalTransform>(k).unwrap(), expected[i]);
            assert_eq!(w.get::<PrefabInstance>(k), Some(&links[i]));
        }
    };
    drag(&mut ui, "#22", "#14");
    check(ui.app.state.world());
    click(&mut ui, "Undo");
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    assert_eq!(parent(ui.app.state.world(), 22), None);
    click(&mut ui, "Redo");
    check(ui.app.state.world());
    click(&mut ui, "Save");
    let state = EditorState::open(&tmp.0).unwrap();
    check(state.world());
    let mut ui = HierarchyUi::with_state(state, 1280);
    drag(&mut ui, "#22", "Scene  showcase.json");
    assert_eq!(parent(ui.app.state.world(), 22), None);
    same(pose(ui.app.state.world(), 24), expected[2]);
    assert!(ui.app.state.undo().unwrap());
    check(ui.app.state.world());
}

#[test]
fn hierarchy_reparent_cycle_and_prefab_member_refuse_without_partial_changes() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    for (from, to, reason) in [
        ("#13", "#15", "cycle"),
        ("#23", "#13", "prefab"),
        ("#14", "#15", "cycle"),
    ] {
        drag(&mut ui, from, to);
        assert_eq!(ui.app.state.world().world_data(), before);
        assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
        assert!(
            ui.app
                .status
                .as_deref()
                .is_some_and(|s| s.to_lowercase().contains(reason)),
            "{:?}",
            ui.app.status
        );
    }
}

pub(super) fn extend(ui: &mut HierarchyUi<'_>, label: &str, range: bool) {
    let pos = text(&ui.frame(vec![]), label);
    let modifiers = if range {
        egui::Modifiers::SHIFT
    } else {
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        }
    };
    for pressed in [true, false] {
        ui.input(egui::RawInput {
            modifiers,
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                },
            ],
            ..Default::default()
        });
    }
    ui.frame(vec![]);
}

#[test]
fn hierarchy_reparent_ctrl_and_shift_remove_descendants_once() {
    for range in [false, true] {
        let tmp = static_project();
        let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
        let original = [13, 14, 15, 22, 23, 24].map(|n| pose(ui.app.state.world(), n));
        click(&mut ui, "#14");
        extend(&mut ui, "#22", range);
        if !range {
            extend(&mut ui, "#15", false);
        }
        drag(&mut ui, "#14", "Scene  showcase.json");
        assert_eq!(parent(ui.app.state.world(), 14), None);
        assert_eq!(parent(ui.app.state.world(), 15), Some(id(14)));
        assert!(ui.app.state.undo().unwrap() && !ui.app.state.can_undo());
        click(&mut ui, "#14");
        extend(&mut ui, "#22", range);
        if !range {
            extend(&mut ui, "#15", false);
        }
        drag(&mut ui, "#22", "#13");
        let w = ui.app.state.world();
        assert_eq!(parent(w, 22), Some(id(13)));
        assert_eq!(parent(w, 14), Some(id(13)));
        assert_eq!(parent(w, 15), Some(id(14)));
        for (n, expected) in [13, 14, 15, 22, 23, 24].into_iter().zip(original) {
            same(pose(w, n), expected);
        }
        assert!(ui.app.state.undo().unwrap() && !ui.app.state.can_undo());
    }
}

#[test]
fn hierarchy_reparent_two_roots_preserve_poses_with_scaled_rotated_parent() {
    let mut w = World::new();
    let mut make = |name: &str, local: Transform| {
        let key = w.spawn((
            super::name(name),
            local,
            GlobalTransform::from_local(&local),
        ));
        w.entity(key).unwrap().raw()
    };
    let a = make(
        "Box A",
        Transform {
            position: [4., 3., -2.],
            ..Default::default()
        },
    );
    let b = make(
        "Box B",
        Transform {
            position: [-3., -7., 2.],
            ..Default::default()
        },
    );
    let q = std::f32::consts::FRAC_1_SQRT_2;
    let p = make(
        "New parent",
        Transform {
            position: [2., 1., 0.],
            rotation: [0., q, 0., q],
            scale: [-1., 3., 2.],
        },
    );
    make(
        "Flat parent",
        Transform {
            scale: [1., 0., 1.],
            ..Default::default()
        },
    );
    let mut ui = HierarchyUi::new(w, 1280);
    let before = ui.app.state.world().world_data();
    let expected = [a, b].map(|n| pose(ui.app.state.world(), n));
    click(&mut ui, "Box A");
    extend(&mut ui, "Box B", false);
    text(&ui.frame(vec![]), "2 selected");
    drag(&mut ui, "Box A", "Flat parent");
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
    assert!(ui
        .app
        .status
        .as_deref()
        .is_some_and(|s| s.contains("zero scale")));
    drag(&mut ui, "Box B", "New parent");
    let w = ui.app.state.world();
    for (n, global) in [a, b].into_iter().zip(expected) {
        assert_eq!(parent(w, n), Some(id(p)));
        same(pose(w, n), global);
        same(
            *w.get::<GlobalTransform>(w.key(id(n)).unwrap()).unwrap(),
            global,
        );
    }
    assert!(ui.app.state.undo().unwrap() && !ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn hierarchy_reparent_new_empty_objects_get_working_world_transforms_on_drop() {
    let mut state = EditorState::default();
    let a = state.spawn_entity("A").unwrap();
    let b = state.spawn_entity("B").unwrap();
    let mut ui = HierarchyUi::with_state(state, 1280);
    let before = ui.app.state.world().world_data();
    drag(&mut ui, &format!("#{b}"), &format!("#{a}"));
    let w = ui.app.state.world();
    assert_eq!(parent(w, b.raw()), Some(a));
    for id in [a, b] {
        assert!(w.has::<GlobalTransform>(w.key(id).unwrap()));
    }
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn hierarchy_reparent_hud_preserves_current_rect_and_undo_restores_offsets() {
    use xgc_world::{UiElement, UiLayoutTree};
    let mut w = World::new();
    let key = w.spawn((
        super::name("Canvas"),
        UiElement {
            offset_min: [20., 40.],
            offset_max: [280., 160.],
            ..Default::default()
        },
    ));
    let owner = w.entity(key).unwrap();
    let key = w.spawn((
        super::name("Health"),
        UiElement {
            anchor_min: [0.3, 0.1],
            anchor_max: [0.7, 0.5],
            ..Default::default()
        },
    ));
    let child = w.entity(key).unwrap();
    let mut ui = HierarchyUi::new(w, 1280);
    ui.app.game.size = [720, 1280];
    let before = ui.app.state.world().world_data();
    let rect = |w: &World| {
        let mut tree = UiLayoutTree::default();
        tree.resolve(w, [720., 1280.]);
        tree.get(child).unwrap().rect
    };
    let start = rect(ui.app.state.world());
    drag(&mut ui, "Health", "Canvas");
    assert_eq!(parent(ui.app.state.world(), child.raw()), Some(owner));
    for (a, b) in start.into_iter().zip(rect(ui.app.state.world())) {
        assert!((a - b).abs() < 0.001);
    }
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn hierarchy_reparent_multiselect_delete_never_erases_filtered_objects() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#13");
    extend(&mut ui, "#14", false);
    extend(&mut ui, "#22", false);
    text(&ui.frame(vec![]), "3 selected");
    click(&mut ui, "Delete");
    text(&ui.frame(vec![]), "Delete 6 objects?");
    click(&mut ui, "Cancel");
    ui.app.object_query = "#13".into();
    ui.frame(vec![]);
    assert!(super::visible_text(&ui.frame(vec![]), "3 selected").is_none());
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn hierarchy_reparent_changed_selection_during_drag_never_moves_a_partial_group() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "#14");
    extend(&mut ui, "#22", false);
    let out = ui.frame(vec![]);
    let from = text(&out, "#14");
    let to = text(&out, "Scene  showcase.json");
    ui.frame(vec![egui::Event::PointerMoved(from)]);
    ui.button(from, true);
    ui.frame(vec![egui::Event::PointerMoved(from + egui::vec2(0., -15.))]);
    ui.frame(vec![egui::Event::PointerMoved(to)]);
    ui.app.state.select(Some(id(22)));
    ui.button(to, false);
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn hierarchy_reparent_cancelled_drag_or_invalid_member_keeps_every_item() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "#14");
    extend(&mut ui, "#23", false);
    drag(&mut ui, "#14", "Scene  showcase.json");
    assert_eq!(ui.app.state.world().world_data(), before);
    click(&mut ui, "#22");
    let out = ui.frame(vec![]);
    let from = text(&out, "#22");
    let to = text(&out, "#13");
    ui.button(from, true);
    ui.frame(vec![egui::Event::PointerMoved(to)]);
    ui.frame(vec![super::key(egui::Key::Escape)]);
    ui.button(to, false);
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
#[ignore = "需要 GPU 和已准备的 XGC_SAVE_PROJECT，只修改内存，截图写入 XGC_WINDOWS_OUTPUT"]
fn hierarchy_reparent_at_three_widths() {
    use super::{
        gpu::{frames_at, pointer, press},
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
        let expected = [14, 15, 22, 23, 24].map(|n| pose(app.state.world(), n));
        frame(&mut app, vec![], None);
        press(width, &mut frame, &mut app, "#14", None);
        for (label, modifiers) in [
            ("#15", egui::Modifiers::SHIFT),
            (
                "#22",
                egui::Modifiers {
                    ctrl: true,
                    command: true,
                    ..Default::default()
                },
            ),
        ] {
            let p = text(&frame(&mut app, vec![], None).0, label);
            frame(&mut app, vec![egui::Event::PointerMoved(p)], None);
            for pressed in [true, false] {
                frame(
                    &mut app,
                    vec![egui::Event::PointerButton {
                        pos: p,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers,
                    }],
                    None,
                );
            }
        }
        assert_eq!(app.state.selection(), [14, 15, 22].map(id));
        for (label, tag) in [("#15", "cycle"), ("#12", "over")] {
            let (screen, _) = frame(
                &mut app,
                vec![],
                Some(&shot(if label == "#15" { "group" } else { "blocked" })),
            );
            text(&screen, "3 selected");
            let from = text(&screen, "#22");
            let to = text(&screen, label);
            frame(&mut app, vec![egui::Event::PointerMoved(from)], None);
            frame(&mut app, vec![pointer(from, true)], None);
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(from + egui::vec2(0., -15.))],
                None,
            );
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(to)],
                Some(&shot(tag)),
            );
            frame(&mut app, vec![pointer(to, false)], None);
            if label == "#15" {
                assert!(!app.state.can_undo());
                assert!(app.state.world().world_data() == before);
                assert!(app.status.as_deref().is_some_and(|s| s.contains("cycle")));
            }
        }
        frame(&mut app, vec![], Some(&shot("moved")));
        let w = app.state.world();
        assert_eq!(parent(w, 14), Some(id(12)));
        assert_eq!(parent(w, 22), Some(id(12)));
        assert_eq!(parent(w, 15), Some(id(14)));
        for (n, global) in [14, 15, 22, 23, 24].into_iter().zip(expected) {
            same(pose(w, n), global);
        }
        press(width, &mut frame, &mut app, "Undo", None);
        frame(&mut app, vec![], Some(&shot("undone")));
        assert!(app.state.world().world_data() == before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

#[test]
fn hierarchy_reparent_protects_prefab_member_from_external_children() {
    let tmp = static_project();
    let state = EditorState::open(&tmp.0).unwrap();
    let w = state.world();
    // 来源删去子项时，恢复预制体会移除该成员，不能给它挂普通子项。
    assert!(w
        .plan_reparent(&[id(14)], Some(id(23)), [720, 1280])
        .is_err());
}

#[test]
fn hierarchy_reparent_protects_prefab_boundaries_even_inside_an_ordinary_branch() {
    let mut w = World::new();
    let outer = w.spawn((
        Transform::default(),
        GlobalTransform::default(),
        PrefabInstance {
            root: true,
            source: "A".into(),
            ..Default::default()
        },
    ));
    let group = w.spawn((Transform::default(), GlobalTransform::default()));
    let container = w.entity(group).unwrap();
    w.spawn((
        Transform::default(),
        GlobalTransform::default(),
        Parent { entity: container },
        PrefabInstance {
            root: true,
            source: "B".into(),
            ..Default::default()
        },
    ));
    assert!(w
        .plan_reparent(&[container], w.entity(outer), [1280, 720])
        .is_err());
}

#[test]
fn hierarchy_reparent_uses_local_fields_for_stale_poses_and_detaches_orphans() {
    let mut w = World::new();
    let key = w.spawn((
        Transform {
            position: [-3., 1., 2.],
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let p = w.entity(key).unwrap();
    let key = w.spawn((
        Transform {
            position: [4., -2., 1.],
            ..Default::default()
        },
        GlobalTransform::default(),
        Parent { entity: id(999) },
    ));
    let orphan = w.entity(key).unwrap();
    let old = w.world_data();
    assert_eq!(w.selection_roots(&[orphan, orphan]).unwrap(), [orphan]);
    assert!(w
        .plan_reparent(&[orphan], None, [1280, 720])
        .unwrap()
        .is_valid());
    let plan = w.plan_reparent(&[orphan], Some(p), [1280, 720]).unwrap();
    assert_eq!(w.world_data(), old);
    let mut state = EditorState::new(w);
    state.apply_edit_plan(&plan).unwrap();
    let w = state.world();
    let k = w.key(orphan).unwrap();
    assert_eq!(w.get::<Transform>(k).unwrap().position, [7., -3., -1.]);
    assert_eq!(w.get::<GlobalTransform>(k).unwrap().position, [4., -2., 1.]);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), old);
}
