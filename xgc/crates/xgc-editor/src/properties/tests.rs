use super::*;
use crate::fixtures::static_project;

fn id(n: u64) -> EntityId {
    EntityId::from_raw(n)
}

fn position(state: &EditorState, target: Option<EntityId>) -> FieldTransaction {
    FieldTransaction::begin(state, target, Transform::ID.0, "position".into())
}

#[test]
fn restored_history_invalidates_the_held_field_until_a_new_press() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(id(13)));
    let mut drag = position(&state, Some(id(13)));
    drag.commit(&mut state, Change::Adjust(Value::Vec3([2., 3., 4.])))
        .unwrap();
    let first = state.world().world_data();
    assert!(state.undo().unwrap());
    assert!(state.redo().unwrap());
    assert!(drag
        .commit(&mut state, Change::Adjust(Value::Vec3([11., 3., 4.])))
        .is_err());
    assert_eq!(state.world().world_data(), first);
    position(&state, Some(id(13)))
        .commit(&mut state, Change::Adjust(Value::Vec3([12., 3., 4.])))
        .unwrap();
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), first);
}

fn shared() -> (crate::scratch::Scratch, EditorState) {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select_many(vec![id(13), id(14)]);
    (tmp, state)
}

fn local(state: &EditorState, n: u64) -> Transform {
    *state
        .world()
        .get::<Transform>(state.world().key(id(n)).unwrap())
        .unwrap()
}

fn name(state: &EditorState, n: u64) -> Value {
    state.world().get_field(id(n), Name::ID, "value").unwrap()
}

#[test]
fn common_fields_filter_partial_components_and_compare_without_history() {
    let (_tmp, state) = shared();
    let before = state.world().world_data();
    let rows = state.common_properties();
    assert!(rows.iter().all(|c| c.id != Parent::ID.0));
    let transform = rows.iter().find(|c| c.id == Transform::ID.0).unwrap();
    for field in &transform.fields {
        let path = &field.schema.name;
        assert_eq!(
            state.mixed_value(transform.id, path, &field.value),
            state
                .world()
                .get_field(id(14), Transform::ID, path)
                .as_ref()
                != Some(&field.value)
        );
    }
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn source_propagates_parent_and_child_together_and_survives_reopen() {
    let (tmp, mut state) = shared();
    let before = state.world().world_data();
    let source = local(&state, 13);
    let leaf = local(&state, 15);
    position(&state, None)
        .commit(&mut state, Change::Use(id(13)))
        .unwrap();
    let after = state.world().world_data();
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
    assert!(state.redo().unwrap());
    assert_eq!(state.world().world_data(), after);
    state.save().unwrap();
    let reopened = EditorState::open(&tmp.0).unwrap();
    let a = GlobalTransform::from_local(&source);
    let b = GlobalTransform::compose(&a, &local(&reopened, 14));
    assert_eq!(local(&reopened, 14).position, source.position);
    assert_eq!(local(&reopened, 15), leaf);
    assert_eq!(reopened.entity_position(id(14)), Some(b.position));
    assert_eq!(
        reopened.entity_position(id(15)),
        Some(GlobalTransform::compose(&b, &leaf).position)
    );
}

#[test]
fn reset_uses_registered_default_once_and_keeps_unselected_local_values() {
    let (_tmp, mut state) = shared();
    let before = state.world().world_data();
    let leaf = local(&state, 15);
    for _ in 0..2 {
        position(&state, None)
            .commit(&mut state, Change::Reset)
            .unwrap();
    }
    for n in [13, 14] {
        assert_eq!(local(&state, n).position, Transform::default().position);
        assert_eq!(state.entity_position(id(n)), Some([0.; 3]));
    }
    assert_eq!(local(&state, 15), leaf);
    assert!(state.undo().unwrap());
    assert!(!state.can_undo());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn one_axis_drag_preserves_other_axes_and_splits_at_save() {
    let (tmp, mut state) = shared();
    let before = state.world().world_data();
    let original = [13, 14].map(|n| local(&state, n).position);
    let mut field = position(&state, None);
    let mut change = |state: &mut EditorState, x: f64| {
        let [_, y, z] = original[0];
        field
            .commit(state, Change::Adjust(Value::Vec3([x, y.into(), z.into()])))
            .unwrap();
        for (n, [_, y, z]) in [13, 14].into_iter().zip(original) {
            assert_eq!(local(state, n).position, [x as f32, y, z]);
        }
    };
    change(&mut state, 1.);
    change(&mut state, 2.);
    state.save().unwrap();
    let midpoint = state.world().world_data();
    change(&mut state, 3.);
    change(&mut state, 4.);
    let end = state.world().world_data();
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), midpoint);
    assert!(!state.is_dirty());
    assert_eq!(
        local(&EditorState::open(&tmp.0).unwrap(), 14).position[0],
        2.
    );
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
    assert!(state.redo().unwrap() && state.redo().unwrap());
    assert_eq!(state.world().world_data(), end);
}

#[test]
fn reordered_or_reopened_selection_rejects_an_old_field() {
    let (tmp, mut state) = shared();
    let mut old = position(&state, None);
    let before = state.world().world_data();
    state.select_many(vec![id(14), id(13)]);
    assert!(old.commit(&mut state, Change::Reset).is_err());
    state.select_many(vec![id(13), id(14)]);
    assert!(old.commit(&mut state, Change::Reset).is_err());
    assert_eq!(state.world().world_data(), before);
    let mut reopened = EditorState::open(&tmp.0).unwrap();
    reopened.select_many(vec![id(13), id(14)]);
    let mut another = position(&state, None);
    assert!(another.commit(&mut reopened, Change::Use(id(13))).is_err());
    assert_eq!(reopened.world().world_data(), before);
    assert!(!state.can_undo() && !reopened.can_undo());
}

#[test]
fn group_rejects_derived_missing_wrong_type_and_unselected_sources_without_losing_redo() {
    let (_tmp, mut state) = shared();
    position(&state, None)
        .commit(&mut state, Change::Reset)
        .unwrap();
    state.undo().unwrap();
    let before = state.world().world_data();
    let mut derived =
        FieldTransaction::begin(&state, None, GlobalTransform::ID.0, "position".into());
    assert!(derived.commit(&mut state, Change::Reset).is_err());
    assert!(position(&state, None)
        .commit(&mut state, Change::Use(id(15)))
        .is_err());
    assert!(position(&state, None)
        .commit(&mut state, Change::Adjust(Value::Bool(true)))
        .is_err());
    state.select_many(vec![id(13), id(123456)]);
    assert!(position(&state, None)
        .commit(&mut state, Change::Reset)
        .is_err());
    assert!(state.can_redo() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn pinned_field_changes_only_the_locked_object_then_undo_restores_it() {
    let (_tmp, mut state) = shared();
    let before = state.world().world_data();
    state.select(Some(id(13)));
    state.toggle_inspector_pin();
    state.select_many(vec![id(14), id(15)]);
    assert!(state.common_properties().is_empty());
    assert!(position(&state, None)
        .commit(&mut state, Change::Reset)
        .is_err());
    let mut field = FieldTransaction::begin(&state, Some(id(13)), Name::ID.0, "value".into());
    let original = name(&state, 14);
    field
        .commit(&mut state, Change::Adjust(Value::String("平台".into())))
        .unwrap();
    assert_eq!(name(&state, 13), Value::String("平台".into()));
    assert_eq!(name(&state, 14), original);
    state.toggle_inspector_pin();
    assert!(field
        .commit(&mut state, Change::Adjust(Value::String("Wrong".into())))
        .is_err());
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn repeat_single_text_value_keeps_redo_and_revision() {
    let (_tmp, mut state) = shared();
    state.select(Some(id(13)));
    let field =
        |s: &EditorState| FieldTransaction::begin(s, Some(id(13)), Name::ID.0, "value".into());
    field(&state)
        .commit(&mut state, Change::Adjust(Value::String("Edited".into())))
        .unwrap();
    state.undo().unwrap();
    let original = name(&state, 13);
    let before = state.world().world_data();
    field(&state)
        .commit(&mut state, Change::Adjust(original))
        .unwrap();
    assert!(
        state.can_redo() && !state.can_undo(),
        "重复输入原值破坏了重做分支"
    );
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn direct_field_writes_cannot_override_a_computed_transform() {
    let (_tmp, mut state) = shared();
    state.select(Some(id(14)));
    let before = state.world().world_data();
    let mut derived = FieldTransaction::begin(
        &state,
        Some(id(14)),
        GlobalTransform::ID.0,
        "position".into(),
    );
    assert!(
        derived
            .commit(&mut state, Change::Adjust(Value::Vec3([11., 12., 13.])))
            .is_err(),
        "派生字段能绕过 Inspector 的只读限制"
    );
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn play_rejects_field_commands_and_invalidates_a_pending_edit_on_stop() {
    let (_tmp, mut state) = shared();
    let before = state.world().world_data();
    let mut edit = position(&state, None);
    state.play(Default::default()).unwrap();
    state.select(Some(id(13)));
    let mut runtime = position(&state, Some(id(13)));
    assert!(runtime
        .commit(&mut state, Change::Adjust(Value::Vec3([3.; 3])))
        .is_err());
    state.stop();
    assert!(edit.commit(&mut state, Change::Reset).is_err());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn invalid_collider_size_keeps_the_prior_value_and_history() {
    let mut world = World::new();
    let key = world.spawn((PhysicsBody {
        shape: "ball".into(),
        ..Default::default()
    },));
    let entity = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(entity));
    let mut edit =
        FieldTransaction::begin(&state, Some(entity), PhysicsBody::ID.0, "radius".into());
    let before = state.world().world_data();
    assert!(edit
        .commit(&mut state, Change::Adjust(Value::F64(0.)))
        .is_err());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
    edit.commit(&mut state, Change::Adjust(Value::F64(3.)))
        .unwrap();
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn prefab_revert_rechecks_source_and_updates_the_subtree_once() {
    use crate::fixtures::tree_prefab;
    let dir = crate::scratch::Scratch::new();
    let path = dir.0.join("tree.prefab.json");
    tree_prefab(&path, 2.);
    let mut state = EditorState::default();
    let root = state.instantiate_prefab_file(&path, None).unwrap();
    state.set_entity_position(root, [7., 0., 0.]).unwrap();
    let child = state
        .entities()
        .iter()
        .find(|r| r.parent == Some(root))
        .unwrap()
        .id;
    state.select(Some(root));
    state.toggle_inspector_pin();
    state.select(Some(child));
    let preview =
        |s: &EditorState| Details::open(s, root, Transform::ID.0, "position".into(), true);
    let before = state.world().world_data();
    let steps = state.undo.len();
    let old = preview(&state);
    tree_prefab(&path, 4.);
    assert!(old.apply(&mut state).is_err());
    assert_eq!(state.world().world_data(), before);
    assert_eq!(state.undo.len(), steps);
    let fresh = preview(&state);
    fresh.apply(&mut state).unwrap();
    assert_eq!(state.entity_position(root).unwrap()[0], 4.);
    assert_eq!(state.entity_position(child).unwrap()[0], 5.);
    assert_eq!(state.selected(), Some(child));
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn an_invalid_parent_cycle_cannot_partially_apply_a_reset() {
    let mut world = World::new();
    let t = Transform {
        position: [1., 2., 3.],
        ..Default::default()
    };
    let a = world.spawn((t, GlobalTransform::from_local(&t), Parent::default()));
    let b = world.spawn((
        t,
        GlobalTransform::from_local(&t),
        Parent {
            entity: world.entity(a).unwrap(),
        },
    ));
    let ids = [a, b].map(|key| world.entity(key).unwrap());
    world.get_mut::<Parent>(a).unwrap().entity = ids[1];
    let mut state = EditorState::new(world);
    state.select_many(ids.to_vec());
    let before = state.world().world_data();
    assert!(position(&state, None)
        .commit(&mut state, Change::Reset)
        .unwrap_err()
        .to_lowercase()
        .contains("cycle"));
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn a_separate_command_cannot_be_folded_into_an_older_drag() {
    let (_tmp, mut state) = shared();
    let mut drag = position(&state, None);
    drag.commit(&mut state, Change::Adjust(Value::Vec3([7., 1., 3.])))
        .unwrap();
    let first = state.world().world_data();
    let mut names = FieldTransaction::begin(&state, None, Name::ID.0, "value".into());
    names.commit(&mut state, Change::Use(id(13))).unwrap();
    assert_eq!(name(&state, 13), name(&state, 14));
    let second = state.world().world_data();
    assert!(drag
        .commit(&mut state, Change::Adjust(Value::Vec3([9., 1., 3.])))
        .is_err());
    assert_eq!(state.world().world_data(), second);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), first);
}

#[test]
fn standalone_global_transform_remains_an_author_field() {
    let mut world = World::new();
    let key = world.spawn((GlobalTransform::default(),));
    let entity = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(entity));
    let mut field = FieldTransaction::begin(
        &state,
        Some(entity),
        GlobalTransform::ID.0,
        "position".into(),
    );
    field
        .commit(&mut state, Change::Adjust(Value::Vec3([3., 5., 7.])))
        .unwrap();
    assert_eq!(state.entity_position(entity), Some([3., 5., 7.]));
    assert!(state.undo().unwrap());
    assert_eq!(state.entity_position(entity), Some([0.; 3]));
}

#[test]
fn nested_animation_edit_resolves_the_registered_path_and_refuses_read_only_state() {
    use xgc_world::{AnimEvent, Animator};
    let mut world = World::new();
    let key = world.spawn((Animator {
        events: vec![AnimEvent::new("Left", 0.25), AnimEvent::new("Right", 0.5)],
        blend_elapsed: 2.5,
        ..Default::default()
    },));
    let entity = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(entity));
    let before = state.world().world_data();
    let field = |s: &EditorState, path: &str| {
        FieldTransaction::begin(s, Some(entity), Animator::ID.0, path.into())
    };
    for path in ["blend_elapsed", "events[2].time", "events[0].missing"] {
        assert!(field(&state, path)
            .commit(&mut state, Change::Adjust(Value::F64(1.)))
            .is_err());
    }
    assert!(!state.can_undo());
    field(&state, "events[1].time")
        .commit(&mut state, Change::Adjust(Value::F64(0.75)))
        .unwrap();
    let animator = state
        .world()
        .get::<Animator>(state.world().key(entity).unwrap())
        .unwrap();
    assert_eq!(
        animator.events,
        vec![AnimEvent::new("Left", 0.25), AnimEvent::new("Right", 0.75)]
    );
    assert_eq!(animator.blend_elapsed, 2.5);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn prefab_preview_expires_on_same_revision_after_undo_or_reopening() {
    let dir = crate::scratch::Scratch::new();
    let path = dir.0.join("source.prefab.json");
    crate::fixtures::tree_prefab(&path, 2.);
    let open = || {
        let mut state = EditorState::default();
        let root = state.instantiate_prefab_file(&path, None).unwrap();
        state.checkpoint();
        state.set_entity_position(root, [7., 0., 0.]).unwrap();
        state.select(Some(root));
        state
    };
    let mut state = open();
    let preview = |s: &EditorState| {
        Details::open(
            s,
            s.inspected().unwrap(),
            Transform::ID.0,
            "position".into(),
            true,
        )
    };
    let mut second = open();
    let same = state.world().world_data();
    assert_eq!(same, second.world().world_data());
    assert!(preview(&state).apply(&mut second).is_err());
    assert_eq!(same, second.world().world_data());
    let old = preview(&state);
    assert!(state.undo().unwrap());
    let root = state.selected().unwrap();
    state.checkpoint();
    state.set_entity_position(root, [11., 0., 0.]).unwrap();
    assert_eq!(same.revision, state.world().revision());
    let fork = state.world().world_data();
    assert!(old.is_stale(&state));
    assert!(old.apply(&mut state).is_err());
    assert_eq!(fork, state.world().world_data());
}

#[test]
fn vector_labels_preserve_plugin_precision_and_shorten_native_coordinates() {
    let v = Value::Vec3([0., 1.05f32.into(), 1.123456789]);
    assert_eq!(
        vector_summary(&v).as_deref(),
        Some("[0, 1.05, 1.123456789]")
    );
    assert!(vector_summary(&Value::Bool(true)).is_none());
}

#[test]
fn stepped_event_time_respects_nested_bounds_and_rejects_stale_edits() {
    use xgc_world::{AnimEvent, Animator};
    let mut world = World::new();
    let key = world.spawn((Animator {
        events: vec![AnimEvent::new("Left", 0.25), AnimEvent::new("Right", 0.02)],
        ..Default::default()
    },));
    let entity = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(entity));
    let before = state.world().world_data();
    let field = |s: &EditorState, path: &str| {
        FieldTransaction::begin(s, Some(entity), Animator::ID.0, path.into())
    };
    for path in ["events[0].name", "events[2].time", "blend_elapsed"] {
        assert!(field(&state, path)
            .commit(&mut state, Change::Step(1))
            .is_err());
    }
    assert_eq!(state.world().world_data(), before);
    let mut drag = field(&state, "events[0].time");
    assert_eq!(drag.commit(&mut state, Change::Step(2)).unwrap(), 1);
    let events = |s: &EditorState| {
        s.world()
            .get::<Animator>(s.world().key(entity).unwrap())
            .unwrap()
            .events
            .clone()
    };
    assert_eq!(
        events(&state),
        [AnimEvent::new("Left", 0.35), AnimEvent::new("Right", 0.02)]
    );
    assert_eq!(drag.commit(&mut state, Change::Step(-80)).unwrap(), 1);
    assert_eq!(
        events(&state),
        [AnimEvent::new("Left", 0.0), AnimEvent::new("Right", 0.02)]
    );
    assert_eq!(drag.commit(&mut state, Change::Step(-1)).unwrap(), 0);
    assert_eq!(state.world().revision(), before.revision + 2);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo() && state.can_redo());
    assert!(drag.commit(&mut state, Change::Step(1)).is_err());
    field(&state, "events[1].time")
        .commit(&mut state, Change::Step(-1))
        .unwrap();
    assert_eq!(
        events(&state),
        [AnimEvent::new("Left", 0.25), AnimEvent::new("Right", 0.0)]
    );
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}
