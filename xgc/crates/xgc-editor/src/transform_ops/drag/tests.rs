//! 同一变换事务既由视口驱动，也能独立检验。测试只看编辑结果和实际保存文件。
use super::*;
use crate::scratch::Scratch;

fn selected() -> (EditorState, EntityId) {
    let mut state = EditorState::demo();
    let id = state.entities()[1].id;
    state.select(Some(id));
    (state, id)
}

fn drag(state: &EditorState, mode: GizmoMode, axis: Option<usize>) -> TransformDrag {
    let entity = state.selected().unwrap();
    let start = *state
        .world()
        .get::<GlobalTransform>(state.world().key(entity).unwrap())
        .unwrap();
    let shape = Gizmo::new(mode, false, start, start.position, 1.);
    TransformDrag::begin(state, entity, shape, axis).unwrap()
}

#[test]
fn snapped_motion_saves_the_preview_in_one_undo_step() {
    let (mut state, id) = selected();
    state.set_entity_position(id, [0.25, 0.125, -0.25]).unwrap();
    let dir = Scratch::new();
    let path = dir.0.join("drag.json");
    state.save_as(&path).unwrap();
    let before = state.world().world_data();
    let mut preview = drag(&state, GizmoMode::Translate, Some(0));
    for _ in 0..8 {
        preview.update(0.125, Some(0.5)).unwrap();
    }
    let shown = preview.world().state_hash();
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty());
    preview.commit(&mut state).unwrap();
    assert_eq!(state.entity_position(id), Some([1.5, 0.125, -0.25]));
    assert_eq!(state.world().state_hash(), shown);
    assert_eq!(state.world().revision(), before.revision + 1);
    let edited = state.world().world_data();
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty());
    assert!(state.redo().unwrap());
    state.save().unwrap();
    assert_eq!(
        EditorState::open(&path).unwrap().world().world_data(),
        edited
    );
}

#[test]
fn stale_release_cannot_replace_a_newer_history_branch() {
    let (mut state, id) = selected();
    state.set_entity_scale(id, [4.; 3]).unwrap();
    let mut preview = drag(&state, GizmoMode::Translate, Some(0));
    preview.update(5., None).unwrap();
    assert!(state.undo().unwrap());
    state.set_entity_scale(id, [3.; 3]).unwrap();
    assert_eq!(state.world().revision(), preview.revision);
    let current = state.world().world_data();
    assert!(preview.commit(&mut state).is_err());
    assert_eq!(state.world().world_data(), current);
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn interrupted_gesture_cannot_follow_a_reused_entity_id() {
    for interrupt in ["selection", "group", "play", "replace", "world"] {
        let (mut state, id) = selected();
        let mut preview = drag(&state, GizmoMode::Scale, None);
        preview.update(0.5, None).unwrap();
        let other = state.entities()[0].id;
        match interrupt {
            "selection" => state.select(Some(other)),
            "group" => state.select_many(vec![id, other]),
            "play" => {
                state.play(Default::default()).unwrap();
                assert!(TransformDrag::begin(&state, id, preview.shape, None).is_err());
                state.stop();
            }
            "replace" => state = selected().0,
            "world" => {
                state.world_mut().unwrap();
            }
            _ => unreachable!(),
        }
        state.select(Some(id));
        let before = state.world().world_data();
        let history = state.undo.len();
        assert!(preview.commit(&mut state).is_err(), "{interrupt}");
        assert_eq!(state.world().world_data(), before);
        assert_eq!(state.undo.len(), history);
    }
}

#[test]
fn cancel_and_return_to_origin_preserve_redo() {
    let (mut state, id) = selected();
    state.set_entity_position(id, [4., 2., 1.]).unwrap();
    assert!(state.undo().unwrap());
    let initial = state.world().world_data();
    let mut canceled = drag(&state, GizmoMode::Rotate, Some(1));
    canceled.update(30., Some(15.)).unwrap();
    drop(canceled);
    let mut returned = drag(&state, GizmoMode::Translate, Some(0));
    returned.update(2., None).unwrap();
    returned.update(-2., None).unwrap();
    returned.commit(&mut state).unwrap();
    assert_eq!(state.world().world_data(), initial);
    assert!(state.redo().unwrap());
    assert_eq!(state.entity_position(id), Some([4., 2., 1.]));
}

#[test]
fn uniform_scale_preserves_ratios_and_cannot_be_committed_twice() {
    let (mut state, id) = selected();
    state.set_entity_scale(id, [1., 2., 3.]).unwrap();
    let mut first = drag(&state, GizmoMode::Scale, None);
    let mut second = drag(&state, GizmoMode::Scale, None);
    first.update(0.5, None).unwrap();
    second.update(2., None).unwrap();
    first.commit(&mut state).unwrap();
    assert!(second.commit(&mut state).is_err());
    assert_eq!(state.entity_scale(id), Some([1.5, 3., 4.5]));
    assert!(state.undo().unwrap());
    assert_eq!(state.entity_scale(id), Some([1., 2., 3.]));
}

#[test]
fn invalid_target_and_motion_do_not_change_the_preview_or_history() {
    let (mut state, id) = selected();
    let mut preview = drag(&state, GizmoMode::Translate, Some(0));
    let other = state.entities()[0].id;
    for (target, axis) in [(id, None), (id, Some(3)), (other, Some(0))] {
        assert!(TransformDrag::begin(&state, target, preview.shape, axis).is_err());
    }
    let before = state.world().world_data();
    assert!(preview.update(f32::NAN, None).is_err());
    assert_eq!(preview.world().world_data(), before);
    preview.commit(&mut state).unwrap();
    assert!(!state.can_undo());
}

#[test]
fn rotation_around_branch_center_and_local_translation_use_the_preview_axes() {
    let (mut state, id) = selected();
    let start = GlobalTransform::default();
    let shape = Gizmo::new(GizmoMode::Rotate, false, start, [1., 0., 0.], 1.);
    let mut rotation = TransformDrag::begin(&state, id, shape, Some(2)).unwrap();
    for delta in [35., 26., 29.] {
        rotation.update(delta, Some(15.)).unwrap();
    }
    rotation.commit(&mut state).unwrap();
    let close = |actual: [f32; 3], expected: [f32; 3]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-5),
            "{actual:?}"
        );
    };
    close(state.entity_position(id).unwrap(), [1., -1., 0.]);
    let world = state.world();
    let rotated = *world
        .get::<GlobalTransform>(world.key(id).unwrap())
        .unwrap();
    let local = Gizmo::new(GizmoMode::Translate, true, rotated, rotated.position, 1.);
    let mut translation = TransformDrag::begin(&state, id, local, Some(0)).unwrap();
    translation.update(2., None).unwrap();
    translation.commit(&mut state).unwrap();
    close(state.entity_position(id).unwrap(), [1., 1., 0.]);
    assert!(state.undo().unwrap());
    close(state.entity_position(id).unwrap(), [1., -1., 0.]);
    assert!(state.undo().unwrap());
    assert_eq!(state.entity_position(id), Some([0.; 3]));
}
