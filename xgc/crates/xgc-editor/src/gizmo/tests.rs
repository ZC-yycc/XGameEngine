use super::*;

const VIEW: [f32; 16] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

#[test]
fn invalid_projection_cannot_offer_a_handle() {
    for point in [
        [f32::NAN, 0., 0.],
        [0., f32::INFINITY, 0.],
        [0., 0., f32::NAN],
    ] {
        assert!(project(VIEW, point, [800., 450.]).is_none());
    }
    for size in [[0., 450.], [800., -1.], [f32::INFINITY, 450.]] {
        assert!(project(VIEW, [0.; 3], size).is_none());
    }
}

const MIN: Point = [33., 20.];
const SIZE: Point = [400., 300.];
const CENTER: Point = [233., 170.];

fn tool(mode: GizmoMode) -> Gizmo {
    Gizmo::new(mode, false, Default::default(), [0.; 3], 0.5)
}

fn pick(mode: GizmoMode, at: Point) -> Option<Handle> {
    tool(mode).guides(VIEW, MIN, SIZE, Some(at), |_| {})
}

#[test]
fn depth_and_finite_viewport_are_required_but_crossing_lines_can_be_clipped() {
    assert_eq!(project(VIEW, [0., 0., 0.], SIZE), Some([200., 150.]));
    assert_eq!(project(VIEW, [-2., 1., 1.], SIZE), Some([-200., 0.]));
    for depth in [-0.01, 1.01] {
        assert_eq!(project(VIEW, [0., 0., depth], SIZE), None);
    }
    for w in [0., -1., f32::NAN, f32::INFINITY] {
        let mut view = VIEW;
        view[15] = w;
        assert!(tool(GizmoMode::Scale)
            .guides(view, MIN, SIZE, Some(CENTER), |_| panic!(
                "无效投影仍有可见手柄"
            ))
            .is_none());
    }
}

#[test]
fn drawn_axes_are_pickable_at_the_viewport_offset_and_stop_at_the_tip() {
    let mode = GizmoMode::Translate;
    let mut seen = Vec::new();
    tool(mode).guides(VIEW, MIN, SIZE, None, |guide| {
        let Guide::Axis { axis, start, end } = guide else {
            panic!("平移模式只绘制轴")
        };
        seen.push(axis);
        assert_eq!(start, CENTER);
        assert_eq!(end, [[333., 170.], [233., 95.]][axis]);
        let handle = pick(mode, end).unwrap();
        assert_eq!(handle.axis, Some(axis));
        assert!((handle.delta(start, end) - 0.5).abs() < 1e-6);
    });
    assert_eq!(seen, [0, 1]);
    assert!(pick(mode, [344., 170.]).is_none());
    assert!(pick(mode, [290., 182.]).is_none());
    assert!(pick(mode, [f32::NAN, 170.]).is_none());
    assert_eq!(pick(mode, [238., 162.]).unwrap().axis, Some(1));
}

#[test]
fn center_wins_scale_overlap_and_commits_one_edit_with_a_non_square_viewport() {
    let mode = GizmoMode::Scale;
    let mut state = EditorState::demo();
    let id = state.entities()[1].id;
    state.select(Some(id));
    let before = state.world().world_data();
    let initial = state.entity_scale(id).unwrap();
    let handle = pick(mode, CENTER).unwrap();
    assert_eq!(handle.axis, None);
    let preview = TransformDrag::begin(&state, id, tool(mode), handle.axis).unwrap();
    let mut drag = Drag {
        preview,
        handle,
        last: CENTER,
    };
    drag.update(Some([249., 170.]), None, None).unwrap();
    drag.update(Some([213., 170.]), Some([249., 146.]), None)
        .unwrap();
    assert_eq!(state.world().world_data(), before);
    let shown = scene_world(&state, Some(&drag)).state_hash();
    assert_ne!(shown, state.world().state_hash());
    drag.preview.commit(&mut state).unwrap();
    assert_eq!(state.world().state_hash(), shown);
    assert_eq!(state.entity_scale(id).unwrap(), initial.map(|s| s * 1.5));
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());

    let x = pick(mode, [244., 170.]).unwrap();
    assert_eq!(x.axis, Some(0));
    assert_eq!(x.delta(CENTER, [273., 80.]), 0.5);
}

#[test]
fn rotation_follows_the_drawn_ellipse_and_crosses_the_angle_seam() {
    let mode = GizmoMode::Rotate;
    let mut axes = Vec::new();
    tool(mode).guides(VIEW, MIN, SIZE, None, |guide| {
        let Guide::Ring { axis, points } = guide else {
            panic!("旋转只绘制环")
        };
        axes.push(axis);
        if axis == 2 {
            let handle = pick(mode, points[10]).unwrap();
            assert_eq!(handle.axis, Some(2));
            assert!((handle.delta(points[10], points[30]) - 90.).abs() < 1e-4);
            assert!((handle.delta(points[38], points[42]) - 18.).abs() < 1e-4);
            assert!((handle.delta(points[42], points[38]) + 18.).abs() < 1e-4);
            assert_eq!(handle.delta(CENTER, points[10]), 0.);
        }
    });
    assert_eq!(axes, [0, 1, 2]);
    let edge = pick(mode, [233., 120.]).unwrap();
    assert_eq!(edge.axis, Some(0));
    assert_eq!(edge.delta([233., 120.], [260., 120.]), 0.);
    assert!((edge.delta([233., 120.], [233., 100.]).abs() - 20.).abs() < 1e-4);
    assert!(pick(mode, [283., 130.]).is_none());
}
