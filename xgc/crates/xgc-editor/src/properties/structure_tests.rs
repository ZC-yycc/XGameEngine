use super::containers::Structure;
use super::{
    components::{Catalog, Target},
    methods, *,
};
use crate::fixtures::containers::{fixture, mode, tuning, weight, Containers, ESCAPED_KEY};
use xgc_reflect::{FieldDescriptor, FieldType, ReflectValue};
use xgc_world::{Actions, AnimEvent, Animator, UiInteraction, Velocity};

fn velocity() -> (EditorState, EntityId) {
    let mut world = World::new();
    let key = world.spawn((Velocity {
        linear: [3., 4., 0.],
    },));
    let entity = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(entity));
    (state, entity)
}

#[test]
fn catalog_rejects_duplicate_managed_and_ambiguous_choices() {
    let (mut state, entity) = velocity();
    let choices = Catalog::open(&state, entity);
    let before = state.world().world_data();
    for name in [
        "",
        "core.",
        "NOT_A_COMPONENT",
        Velocity::NAME,
        Parent::NAME,
        PrefabInstance::NAME,
    ] {
        assert!(choices.search(name).1.is_none(), "{name}");
        assert!(choices.target.add(&mut state, name).is_err(), "{name}");
    }
    assert_eq!(before, state.world().world_data());
    assert!(!state.can_undo());
    let (rows, submit) = choices.search(" TrAnSfOrM ");
    assert!(rows.len() > 1 && submit.is_none());
    let (_, submit) = choices.search(" CORE.TRANSFORM ");
    choices.target.add(&mut state, submit.unwrap()).unwrap();
    assert!(state.undo().unwrap());
    assert_eq!(before, state.world().world_data());
    assert!(!state.can_undo());
    assert!(state.can_redo());
}

#[test]
fn invalid_argument_path_cannot_change_a_different_parameter() {
    let (state, _) = velocity();
    let schema = state.component_registry().get(Velocity::ID).unwrap();
    let method = schema
        .methods
        .iter()
        .find(|m| m.name == "scale_speed")
        .unwrap();
    let field = &method.parameters[0];
    let mut arg = field.default.clone();
    for (name, value) in [
        ("other", Value::F64(2.)),
        ("factor", Value::Bool(true)),
        ("factor", Value::F64(f64::NAN)),
    ] {
        assert!(
            !methods::edit_argument(field, &mut arg, name, value),
            "{name}"
        );
        assert_eq!(arg, field.default);
    }
}

#[test]
fn picker_drafts_and_calls_expire_with_selection_or_scene() {
    for replace in [false, true] {
        let (mut state, entity) = velocity();
        let catalog = Catalog::open(&state, entity);
        let key = Draft::new(&state, "old");
        let args = Draft::new(&state, vec![Value::F64(0.3)]);
        if replace {
            (state, _) = velocity();
        } else {
            state.select(None);
            state.select(Some(entity));
        }
        let before = state.world().world_data();
        assert!(key.take(&state).is_none());
        assert!(args.take(&state).is_none());
        let old = catalog.target;
        assert!(old.add(&mut state, Transform::NAME).is_err());
        assert!(old.remove(&mut state, Velocity::ID.0, [1280, 720]).is_err());
        assert!(old.invoke(&mut state, Velocity::ID.0, "stop", &[]).is_err());
        assert_eq!(state.world().world_data(), before);
        assert!(!state.can_undo());
    }
}

fn pinned() -> (crate::scratch::Scratch, EditorState, EntityId, EntityId) {
    let tmp = crate::fixtures::static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let object = EntityId::from_raw(14);
    let selected = EntityId::from_raw(15);
    state.select(Some(object));
    state.toggle_inspector_pin();
    state.select(Some(selected));
    (tmp, state, object, selected)
}

#[test]
fn pinned_component_add_and_remove_touch_only_the_locked_object() {
    let (_tmp, mut state, object, selected) = pinned();
    let before = state.world().world_data();
    let catalog = Catalog::open(&state, object);
    let (rows, enter) = catalog.search(" VeLo ");
    assert_eq!(rows.len(), 1);
    catalog.target.add(&mut state, enter.unwrap()).unwrap();
    let added = state.world().world_data();
    let world = state.world();
    assert_eq!(
        *world.get::<Velocity>(world.key(object).unwrap()).unwrap(),
        Velocity::default_value()
    );
    assert!(!world.has::<Velocity>(world.key(selected).unwrap()));
    assert!(catalog
        .target
        .remove(&mut state, Velocity::ID.0, [1280, 720])
        .is_err());
    assert!(Target::capture(&state, selected)
        .add(&mut state, Velocity::NAME)
        .is_err());
    let next = Catalog::open(&state, object);
    let (rows, submit) = next.search("velo");
    assert!(rows[0].present && submit.is_none());
    next.target
        .remove(&mut state, Velocity::ID.0, [1280, 720])
        .unwrap();
    assert_eq!(state.selected(), Some(selected));
    assert_eq!(state.undo.len(), 2);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), added);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(state.redo().unwrap());
    assert_eq!(state.world().world_data(), added);
}

#[test]
fn detach_preserves_the_locked_pose_and_protects_prefab_links() {
    let (_tmp, mut state, object, selected) = pinned();
    let before = state.world().world_data();
    let world = state.world();
    let global = |world: &World, entity| {
        *world
            .get::<GlobalTransform>(world.key(entity).unwrap())
            .unwrap()
    };
    let poses = [global(world, object), global(world, selected)];
    let parent = |world: &World, entity| {
        world
            .get::<Parent>(world.key(entity).unwrap())
            .map(|p| p.entity)
    };
    let sibling_parent = parent(world, selected);
    assert!(parent(world, object).is_some());
    Target::capture(&state, object)
        .remove(&mut state, Parent::ID.0, [1280, 720])
        .unwrap();
    assert_eq!(parent(state.world(), object), None);
    assert_eq!(parent(state.world(), selected), sibling_parent);
    assert_eq!(state.selected(), Some(selected));
    assert_eq!(
        [
            global(state.world(), object),
            global(state.world(), selected)
        ],
        poses
    );
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    if state.inspector_pin().is_some() {
        state.toggle_inspector_pin();
    }
    let linked = EntityId::from_raw(23);
    state.select(Some(linked));
    let target = Target::capture(&state, linked);
    for id in [Parent::ID, PrefabInstance::ID] {
        assert!(target.remove(&mut state, id.0, [1280, 720]).is_err());
    }
    assert!(state.can_redo() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn play_and_stop_do_not_accept_structure_or_method_commands() {
    let (mut state, entity) = velocity();
    let before = state.world().world_data();
    let old = Target::capture(&state, entity);
    state.play(Default::default()).unwrap();
    state.select(Some(entity));
    let runtime = Target::capture(&state, entity);
    assert!(runtime.add(&mut state, Transform::NAME).is_err());
    assert!(runtime
        .remove(&mut state, Velocity::ID.0, [1280, 720])
        .is_err());
    assert!(runtime
        .invoke(&mut state, Velocity::ID.0, "stop", &[])
        .is_err());
    state.stop();
    for target in [old, runtime] {
        assert!(target
            .invoke(&mut state, Velocity::ID.0, "stop", &[])
            .is_err());
    }
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn method_defaults_and_read_are_local_until_one_valid_call() {
    let (mut state, entity) = velocity();
    let target = Target::capture(&state, entity);
    let before = state.world().world_data();
    let component = Velocity::ID.0;
    let schema = state.component_registry().get(Velocity::ID).unwrap();
    let method = schema
        .methods
        .iter()
        .find(|m| methods::matches(m, "scale speed", false))
        .unwrap();
    let mut args = methods::defaults(method);
    assert_eq!(args, [Value::F64(0.)]);
    assert!(methods::edit_argument(
        &method.parameters[0],
        &mut args[0],
        "factor",
        Value::F64(2.)
    ));
    let draft = Draft::new(&state, args);
    assert_eq!(
        target.invoke(&mut state, component, "speed", &[]).unwrap(),
        Some(Value::F64(5.))
    );
    for args in [
        vec![],
        vec![Value::Bool(true)],
        vec![Value::F64(f64::INFINITY)],
    ] {
        assert!(target
            .invoke(&mut state, component, "scale_speed", &args)
            .is_err());
    }
    assert!(target
        .invoke(&mut state, component, "reset_local", &[])
        .is_err());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
    let args = draft.take(&state).unwrap();
    assert_eq!(
        target
            .invoke(&mut state, component, "scale_speed", &args)
            .unwrap(),
        None
    );
    assert_eq!(
        state
            .world()
            .get::<Velocity>(state.world().key(entity).unwrap())
            .unwrap()
            .linear,
        [6., 8., 0.]
    );
    assert!(target
        .invoke(&mut state, component, "scale_speed", &args)
        .is_err());
    assert!(state.undo().unwrap());
    let restored = Target::capture(&state, entity);
    restored
        .invoke(&mut state, component, "scale_speed", &[Value::F64(1.)])
        .unwrap();
    assert!(state.can_redo() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn reset_local_propagates_to_children_and_restores_in_one_undo() {
    let (_tmp, mut state, parent, child) = pinned();
    let before = state.world().world_data();
    let position = |world: &World, id| {
        world
            .get::<GlobalTransform>(world.key(id).unwrap())
            .unwrap()
            .position
    };
    let original = position(state.world(), child);
    let target = Target::capture(&state, parent);
    target
        .invoke(&mut state, Transform::ID.0, "reset_local", &[])
        .unwrap();
    assert_eq!(
        *state
            .world()
            .get::<Transform>(state.world().key(parent).unwrap())
            .unwrap(),
        Transform::default()
    );
    assert_ne!(position(state.world(), child), original);
    assert_eq!(state.selected(), Some(child));
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

fn structure(
    state: &mut EditorState,
    id: ComponentId,
    path: &str,
    op: Structure<'_>,
) -> Result<usize, String> {
    let target = state.inspected().unwrap();
    let parsed = FieldPath::parse(path).unwrap();
    let root = state
        .component_registry()
        .get(id)
        .unwrap()
        .fields
        .iter()
        .find(|f| f.name == parsed.root())
        .unwrap();
    let schema = parsed.writable_schema(root)?;
    let before = state
        .world()
        .get_field(target, id, path)
        .ok_or("Missing field")?;
    let next = op.apply(schema, &before).ok_or("Invalid operation")?;
    FieldTransaction::begin(state, Some(target), id.0, path.to_owned())
        .commit(state, Change::Adjust(next))
}

#[test]
fn map_keys_use_literal_identity_and_schema_defaults_with_undo() {
    let (mut state, entity) = fixture();
    let before = state.world().world_data();
    let map = Containers::ID;
    let change = |s: &mut EditorState, op| structure(s, map, "entries", op);
    assert!(change(&mut state, Structure::Insert(ESCAPED_KEY)).is_err());
    assert!(change(&mut state, Structure::RemoveKey("unknown")).is_err());
    assert!(!state.can_undo());
    let path = format!("entries{}.weight", FieldPath::key_segment(ESCAPED_KEY));
    FieldTransaction::begin(&state, Some(entity), map.0, path.clone())
        .commit(&mut state, Change::Adjust(Value::F64(8.5)))
        .unwrap();
    assert_eq!(change(&mut state, Structure::Insert("second")).unwrap(), 1);
    assert_eq!(
        state.world().get_field(entity, map, "entries[\"second\"]"),
        Some(weight(0.25))
    );
    assert_eq!(
        state.world().get_field(entity, map, &path),
        Some(Value::F64(8.5))
    );
    assert_eq!(
        change(&mut state, Structure::RemoveKey(ESCAPED_KEY)).unwrap(),
        1
    );
    assert_eq!(state.world().get_field(entity, map, &path), None);
    for _ in 0..3 {
        assert!(state.undo().unwrap());
    }
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn enum_replaces_payload_once_and_rejects_the_inactive_path() {
    let (mut state, entity) = fixture();
    let before = state.world().world_data();
    let id = Containers::ID;
    let switch =
        |s: &mut EditorState, name: &str| structure(s, id, "mode", Structure::Switch(name));
    for name in ["Missing", "Disabled"] {
        assert!(switch(&mut state, name).is_err());
    }
    assert!(!state.can_undo());
    switch(&mut state, "Tuned").unwrap();
    let value = mode("Tuned", tuning(0.75));
    assert_eq!(
        state.world().get_field(entity, id, "mode"),
        Some(value.clone())
    );
    let threshold = |s: &EditorState| {
        FieldTransaction::begin(s, Some(entity), id.0, "mode.Tuned.threshold".into())
    };
    threshold(&state)
        .commit(&mut state, Change::Adjust(Value::F64(1.25)))
        .unwrap();
    switch(&mut state, "Disabled").unwrap();
    assert!(threshold(&state)
        .commit(&mut state, Change::Adjust(Value::F64(9.)))
        .is_err());
    switch(&mut state, "Tuned").unwrap();
    assert_eq!(state.world().get_field(entity, id, "mode"), Some(value));
    for _ in 0..4 {
        assert!(state.undo().unwrap());
    }
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn list_uses_typed_defaults_and_rejects_expired_indices() {
    let mut world = World::new();
    let key = world.spawn((Animator {
        events: vec![AnimEvent::new("step", 0.25)],
        ..Default::default()
    },));
    let entity = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(entity));
    let before = state.world().world_data();
    let edit = |s: &mut EditorState, op| structure(s, Animator::ID, "events", op);
    let stale = Target::capture(&state, entity);
    assert!(edit(&mut state, Structure::RemoveIndex(1)).is_err());
    let mut remove = FieldTransaction::begin(&state, Some(entity), Animator::ID.0, "events".into());
    edit(&mut state, Structure::Append).unwrap();
    let new = state.world().world_data();
    assert!(!stale.current(&state));
    assert!(remove
        .commit(&mut state, Change::Adjust(Value::List(vec![])))
        .is_err());
    assert_eq!(state.world().world_data(), new);
    edit(&mut state, Structure::RemoveIndex(0)).unwrap();
    let world = state.world();
    assert_eq!(
        world
            .get::<Animator>(world.key(entity).unwrap())
            .unwrap()
            .events,
        [AnimEvent::new("event", 0.)]
    );
    assert!(state.undo().unwrap() && state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn sublist_uses_its_own_schema_and_only_changes_one_row() {
    let flag = FieldDescriptor::new("flag", FieldType::Bool, Value::Bool(true));
    let row = FieldDescriptor::new("row", FieldType::List(Box::new(flag)), Value::List(vec![]));
    let mut schema = FieldSchema::from(FieldDescriptor::new(
        "flags",
        FieldType::List(Box::new(row)),
        Value::List(vec![]),
    ));
    let mut draft = Value::List(vec![Value::List(vec![]), Value::List(vec![])]);
    let path = FieldPath::parse("flags[0]").unwrap();
    let edited = Structure::Append
        .apply(
            path.writable_schema(&schema).unwrap(),
            path.read(&draft).unwrap(),
        )
        .unwrap();
    assert!(methods::edit_argument(
        &schema, &mut draft, "flags[0]", edited
    ));
    assert_eq!(
        draft,
        Value::List(vec![
            Value::List(vec![Value::Bool(true)]),
            Value::List(vec![])
        ])
    );
    let before = draft.clone();
    schema.read_only = true;
    assert!(!methods::edit_argument(
        &schema,
        &mut draft,
        "flags[0][0]",
        Value::Bool(false)
    ));
    assert!(Structure::Append.apply(&schema, &draft).is_none());
    assert_eq!(draft, before);
}

#[test]
fn event_actions_bind_only_allowed_methods_and_restore_the_list() {
    let mut world = World::new();
    let key = world.spawn((
        Actions::default(),
        UiInteraction::default(),
        Transform::default(),
    ));
    let entity = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(entity));
    let before = state.world().world_data();
    let choices = methods::available(&state, entity);
    assert!(!choices.iter().any(|(_, m)| m.name == "local_position"));
    let events = methods::events(&state, entity);
    assert_eq!(events, [""]);
    let binding = methods::new_action(&state, entity, &events[0]);
    assert_eq!(binding.target, entity);
    assert_eq!(binding.method, "translate");
    assert_eq!(binding.args().unwrap(), [Value::Vec3([0.; 3])]);
    let value = vec![binding].to_value();
    let mut edit = FieldTransaction::begin(&state, Some(entity), Actions::ID.0, "bindings".into());
    edit.commit(&mut state, Change::Adjust(value.clone()))
        .unwrap();
    assert_eq!(
        state.world().get_field(entity, Actions::ID, "bindings"),
        Some(value.clone())
    );
    structure(
        &mut state,
        Actions::ID,
        "bindings",
        Structure::RemoveIndex(0),
    )
    .unwrap();
    assert!(state.undo().unwrap());
    assert_eq!(
        state.world().get_field(entity, Actions::ID, "bindings"),
        Some(value)
    );
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}
