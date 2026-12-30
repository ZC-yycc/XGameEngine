//! 分组只能产生一个容器和一笔撤销记录，失败时不得领用项目身份。
use super::{egui, key, EditorState, EntityId, HierarchyUi, Name, Parent};
use crate::app::first_frame_tests::static_project;
use xgc_world::GlobalTransform;

fn command() -> egui::Event {
    let mut event = key(egui::Key::G);
    if let egui::Event::Key { modifiers, .. } = &mut event {
        *modifiers = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
    }
    event
}

fn group(ui: &mut HierarchyUi<'_>) {
    ui.frame(vec![]);
    ui.input(egui::RawInput {
        modifiers: egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
        events: vec![command()],
        ..Default::default()
    });
}

fn pose(state: &EditorState, id: EntityId) -> GlobalTransform {
    let world = state.world();
    *world
        .get::<GlobalTransform>(world.key(id).unwrap())
        .unwrap()
}

#[test]
fn scene_group_one_id_one_undo_and_preserved_pose_on_reopen() {
    let tmp = static_project();
    let manifest = tmp.0.join("project.xgc");
    let next = || xgc_store::load_project(&manifest).unwrap().next_entity_id;
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    let first = EntityId::from_raw(next());
    let ids = [13, 14, 15, 22, 23, 24].map(EntityId::from_raw);
    let poses = ids.map(|id| pose(&ui.app.state, id));
    let center =
        std::array::from_fn::<_, 3, _>(|i| (poses[0].position[i] + poses[3].position[i]) * 0.5);
    ui.app.state.select_many(vec![ids[0], ids[1], ids[3]]);
    group(&mut ui);
    let state = &mut ui.app.state;
    assert_eq!(
        state.world().len(),
        before.entities.len() + 1,
        "Ctrl+G 没有创建容器"
    );
    assert_eq!(state.selected(), Some(first));
    assert_eq!(next(), first.raw() + 1);
    let check = |state: &EditorState| {
        let w = state.world();
        assert_eq!(w.get::<Name>(w.key(first).unwrap()).unwrap().value, "Group");
        assert_eq!(pose(state, first).position, center);
        for (i, id) in ids.into_iter().enumerate() {
            assert_eq!(
                w.get::<Parent>(w.key(id).unwrap()).unwrap().entity,
                if i % 3 == 0 { first } else { ids[i - 1] }
            );
            let current = pose(state, id);
            assert_eq!(current.rotation, poses[i].rotation);
            assert_eq!(current.scale, poses[i].scale);
            for j in 0..3 {
                assert!((current.position[j] - poses[i].position[j]).abs() < 1e-5);
            }
        }
    };
    check(state);
    assert!(state.undo().unwrap());
    assert!(state.world().world_data() == before && !state.can_undo());
    assert!(state.redo().unwrap());
    super::unsaved::click(&mut ui, "Save");
    check(&EditorState::open(&tmp.0).unwrap());
}

#[test]
fn scene_group_refuses_linked_child_before_claim() {
    let tmp = static_project();
    let file = tmp.0.join("project.xgc");
    let disk = std::fs::read(&file).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    ui.app
        .state
        .select_many([13, 23].map(EntityId::from_raw).to_vec());
    group(&mut ui);
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    assert_eq!(std::fs::read(&file).unwrap(), disk);
    assert!(ui
        .app
        .status
        .as_deref()
        .is_some_and(|m| m.contains("prefab root")));
}

#[test]
#[ignore = "需要 GPU，使用临时工程和 XGC_WINDOWS_OUTPUT"]
fn scene_group_menu_and_world_pose_at_three_widths() {
    use super::{
        gpu::{frames_at, press},
        instances::secondary,
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let scratch = static_project();
        let mut app = EditorApp::new(EditorState::open(&scratch.0).unwrap(), Default::default());
        app.content_open = Some(false);
        let before = app.state.world().world_data();
        let mut frame = frames_at(width, height, Instant::now);
        let selected = [13, 14, 22].map(EntityId::from_raw);
        app.state.select_many(selected.to_vec());
        frame(&mut app, vec![], None);
        let pos = super::search::left(&frame(&mut app, vec![], None).0, "Platform").unwrap();
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for pressed in [true, false] {
            frame(&mut app, vec![secondary(pos, pressed)], None);
        }
        press(
            width,
            &mut frame,
            &mut app,
            "Group Selection",
            Some(&out.join(format!("menu-{width}.png"))),
        );
        let new = app.state.selected().expect("分组后应选中容器");
        let world = app.state.world();
        assert_eq!(world.len(), before.entities.len() + 1);
        for id in [selected[0], selected[2]] {
            assert_eq!(
                world.get::<Parent>(world.key(id).unwrap()).unwrap().entity,
                new
            );
        }
        frame(&mut app, vec![key(egui::Key::F)], None);
        frame(
            &mut app,
            vec![],
            Some(&out.join(format!("group-{width}.png"))),
        );
        press(width, &mut frame, &mut app, "Undo", None);
        frame(
            &mut app,
            vec![],
            Some(&out.join(format!("undo-{width}.png"))),
        );
        assert!(app.state.world().world_data() == before && !app.state.can_undo());
    }
}

#[test]
fn scene_group_siblings_keep_transformed_parent_and_reject_singular_scale() {
    use xgc_world::{Transform, World};
    let mut w = World::new();
    let parent = Transform {
        position: [10., 3., -5.],
        scale: [2., 3., 4.],
        rotation: [0., 0., 1., 0.],
    };
    let pose = GlobalTransform::from_local(&parent);
    let key = w.spawn((parent, pose));
    let id = w.entity(key).unwrap();
    let children = [-3., 5.].map(|x| {
        let local = Transform {
            position: [x, 1., 2.],
            ..Default::default()
        };
        let k = w.spawn((
            local,
            GlobalTransform::compose(&pose, &local),
            Parent { entity: id },
        ));
        w.entity(k).unwrap()
    });
    let center = w.next_entity_id();
    let original = children.map(|child| *w.get::<GlobalTransform>(w.key(child).unwrap()).unwrap());
    let plan = w.plan_group(&children, center).unwrap();
    let applied = w.apply(&plan).unwrap();
    assert_eq!(w.get::<Parent>(w.key(center).unwrap()).unwrap().entity, id);
    assert_eq!(
        w.get::<Transform>(w.key(center).unwrap()).unwrap().position,
        [1., 1., 2.]
    );
    for (child, before) in children.into_iter().zip(original) {
        assert_eq!(
            *w.get::<GlobalTransform>(w.key(child).unwrap()).unwrap(),
            before
        );
    }
    w.revert(&applied).unwrap();
    w.get_mut::<Transform>(key).unwrap().scale[0] = 0.;
    let before = w.world_data();
    assert!(w.plan_group(&children, center).is_err());
    assert!(w.world_data() == before);
}
