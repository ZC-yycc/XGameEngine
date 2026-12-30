//! 验证操作落在整棵分支上，界面只发起一次可撤销命令。
use super::{click, global, group, id, local, static_project, EditorState, HierarchyUi};
use crate::app::{
    hierarchy_tests::gpu::{frames_at, press},
    EditorApp,
};
use std::{path::PathBuf, time::Instant};

#[test]
fn selection_transform_mixed_parent_child_moves_once_and_round_trips() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    group(&mut ui, 13, 14);
    let before = ui.app.state.world().world_data();
    let original = [13, 14, 15, 22].map(|n| global(&ui.app.state, n));
    let child = local(&ui.app.state, 14);
    click(&mut ui, "Transform Selection");
    click(&mut ui, "Move X");
    for (n, point) in [13, 14, 15, 22].into_iter().zip(original) {
        let mut target = point;
        if n != 22 {
            target[0] += 1.;
        }
        assert_eq!(global(&ui.app.state, n), target);
    }
    assert_eq!(local(&ui.app.state, 14), child);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    let reopened = EditorState::open(&tmp.0).unwrap();
    assert_eq!(global(&reopened, 15)[0], original[2][0] + 1.);
}

#[test]
#[ignore = "需要 GPU，使用临时工程和 XGC_WINDOWS_OUTPUT"]
fn selection_transform_world_axes_at_three_widths() {
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let scratch = static_project();
        let mut app = EditorApp::new(EditorState::open(&scratch.0).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let mut frame = frames_at(width, height, Instant::now);
        app.content_open = Some(false);
        let selected = vec![id(13), id(14), id(22)];
        app.state.select_many(selected.clone());
        let [a, b] = [13, 22].map(|n| global(&app.state, n));
        assert_ne!(a[0], b[0]);
        let center = std::array::from_fn::<_, 3, _>(|i| (a[i] + b[i]) * 0.5);
        let check = |actual: [f32; 3], expected: [f32; 3]| {
            assert!(
                (0..3).all(|i| (actual[i] - expected[i]).abs() < 1e-4),
                "{actual:?} != {expected:?}"
            )
        };
        press(width, &mut frame, &mut app, "Transform Selection", None);
        for (label, tag) in [
            ("Move Y", "move"),
            ("Rotate Z", "rotate"),
            ("Scale Group", "scale"),
            ("Align X", "align"),
        ] {
            app.state.select_many(selected.clone());
            press(width, &mut frame, &mut app, label, None);
            frame(&mut app, vec![], None);
            frame(
                &mut app,
                vec![],
                Some(&out.join(format!("{tag}-{width}.png"))),
            );
            for (n, p) in [(13, a), (22, b)] {
                let goal = match tag {
                    "move" => [p[0], p[1] + 1., p[2]],
                    "rotate" => [
                        center[0] - (p[1] - center[1]),
                        center[1] + p[0] - center[0],
                        p[2],
                    ],
                    "scale" => std::array::from_fn(|i| 2. * p[i] - center[i]),
                    _ => [center[0], p[1], p[2]],
                };
                check(global(&app.state, n), goal);
            }
            assert!(app.state.undo().unwrap());
            assert!(app.state.world().world_data() == before);
            assert!(!app.state.is_dirty());
        }
    }
}

#[test]
fn selection_transform_refuses_orphans_cycles_singular_parents_and_invalid_factors() {
    use super::{GlobalTransform, Parent, Transform, World};
    use xgc_world::SelectionTransform::{Move, Scale};
    let mut w = World::new();
    let regular = w.spawn((Transform::default(), GlobalTransform::default()));
    let valid = w.entity(regular).unwrap();
    let parent = w.spawn((
        Transform {
            scale: [0., 1., 1.],
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let owner = w.entity(parent).unwrap();
    let k = w.spawn((
        Transform::default(),
        GlobalTransform::default(),
        Parent { entity: owner },
    ));
    let child = w.entity(k).unwrap();
    let attempt = |w: &World| {
        let snapshot = w.world_data();
        assert!(w
            .plan_selection_transform(&[valid, child], Move([1., 0., 0.]))
            .is_err());
        assert!(snapshot == w.world_data());
    };
    attempt(&w);
    w.get_mut::<Parent>(k).unwrap().entity = id(999);
    attempt(&w);
    w.get_mut::<Parent>(k).unwrap().entity = child;
    attempt(&w);
    assert!(w
        .plan_selection_transform(&[valid, owner], Scale(f32::NAN))
        .is_err());
    assert!(w
        .plan_selection_transform(&[valid, owner], Scale(-1.))
        .is_err());
}
