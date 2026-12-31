//! 在两层变体上验证动画图字段对位。换序、插入、删除均通过真实写回及重解析。
use super::*;
use xgc_world::{
    AnimLayer, AnimationLayers, AnimationState, StateDef, StateMachine, TransitionCondition,
    TransitionDef,
};

const IDLE: &str = "待机[\"A\"]\\B";
const PARAM: &str = "v.layers[0].\"速度\"";
fn machine() -> StateMachine {
    let edge = |when| TransitionDef {
        from: Some(IDLE.into()),
        to: "Run".into(),
        when: Some(when),
        duration: 0.25,
    };
    StateMachine {
        initial: IDLE.into(),
        states: [IDLE, "Run"]
            .map(|s| StateDef {
                name: s.into(),
                clip: s.into(),
                ..Default::default()
            })
            .to_vec(),
        transitions: vec![
            edge(TransitionCondition::AtLeast {
                parameter: PARAM.into(),
                value: 0.5,
            }),
            edge(TransitionCondition::Below {
                parameter: PARAM.into(),
                value: 0.125,
            }),
        ],
    }
}
fn base(change: impl FnOnce(&mut AnimationState, &mut AnimationLayers)) -> WorldData {
    let mut data = base_asset([1.; 3], [1.; 3]);
    let mut state = AnimationState {
        machine: machine(),
        parameters: [(PARAM.into(), 0.25)].into(),
        ..Default::default()
    };
    let mut layers = AnimationLayers {
        layers: vec![
            AnimLayer {
                name: "上身.A".into(),
                machine: Some(machine()),
                parameters: state.parameters.clone(),
                mask: vec!["Arm".into(), "Head".into()],
                ..Default::default()
            },
            AnimLayer {
                name: "Legs".into(),
                clip: "Run".into(),
                ..Default::default()
            },
        ],
    };
    change(&mut state, &mut layers);
    data.entities[0].components.extend([
        ComponentData::from_component(&state),
        ComponentData::from_component(&layers),
    ]);
    data
}

fn setup() -> (Fixture, EditorState, EntityId) {
    let f = Fixture::new();
    write_flat(&f.0.join(BASE), base(|_, _| {}));
    write_meta(&f.0.join(BASE_META), BASE_GUID);
    write_variant(&f.0.join(VARIANT));
    write_meta(&f.0.join(VARIANT_META), VARIANT_GUID);
    write_variant_layer(&f.0.join(LEAF), VARIANT_GUID, Vec::new());
    write_meta(&f.0.join(LEAF_META), LEAF_GUID);
    let mut editor = EditorState::open(&f.0).unwrap();
    let id = editor
        .instantiate_prefab_file(Path::new(LEAF), None)
        .unwrap();
    editor.save().unwrap();
    (f, editor, id)
}
fn reverse(m: &mut StateMachine) {
    m.states.reverse();
    m.transitions.reverse();
    m.states[0].speed = 2.0;
    m.states.insert(
        0,
        StateDef {
            name: "Jump".into(),
            clip: "Jump".into(),
            ..Default::default()
        },
    );
}
fn read(editor: &EditorState, id: EntityId) -> (&AnimationState, &AnimationLayers) {
    let w = editor.world();
    let key = w.key(id).unwrap();
    (w.get(key).unwrap(), w.get(key).unwrap())
}
#[test]
fn state_follows_name_on_reorder_insert_and_reopen() {
    let (f, mut editor, id) = setup();
    editor
        .edit_field(
            id,
            AnimationState::ID.0,
            "machine.states[0].speed",
            Value::F64(3.25),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(&f.0.join(BASE), base(|s, _| reverse(&mut s.machine)));
    let files = f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE]);
    editor.revert_selected_prefab().unwrap();
    let verify = |editor: &EditorState, id| {
        let rows = &read(editor, id).0.machine.states;
        assert_eq!(
            rows.iter()
                .map(|s| (s.name.as_str(), s.speed))
                .collect::<Vec<_>>(),
            [("Jump", 1.), ("Run", 2.), (IDLE, 3.25)]
        );
    };
    verify(&editor, id);
    assert_eq!(files, f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE]));
    assert!(editor.undo().unwrap());
    assert_eq!(read(&editor, id).0.machine.states.len(), 2);
    assert!(editor.redo().unwrap());
    editor.save().unwrap();
    let mut opened = EditorState::open(&f.0).unwrap();
    let root = opened
        .instantiate_prefab_file(Path::new(LEAF), None)
        .unwrap();
    verify(&opened, root);
}
#[test]
fn edges_with_same_endpoints_keep_condition_identity() {
    let (f, mut editor, id) = setup();
    for (path, value) in [
        ("machine.transitions[0].duration", 0.75),
        ("machine.transitions[1].when.Below.value", 0.375),
    ] {
        editor
            .edit_field(id, AnimationState::ID.0, path, Value::F64(value))
            .unwrap();
    }
    editor.apply_selected_prefab().unwrap();
    write_flat(&f.0.join(BASE), base(|s, _| reverse(&mut s.machine)));
    editor.revert_selected_prefab().unwrap();
    let edges = &read(&editor, id).0.machine.transitions;
    assert_eq!(edges[0].duration, 0.25);
    assert_eq!(edges[1].duration, 0.75);
    assert!(matches!(
        edges[0].when,
        Some(TransitionCondition::Below { value: 0.375, .. })
    ));
}
#[test]
fn layer_nested_bindings_keep_map_keys_and_whole_mask() {
    let (f, mut editor, id) = setup();
    for (path, value) in [
        ("layers[0].weight", Value::F64(0.5)),
        (
            "layers[0].machine.Enabled.states[0].speed",
            Value::F64(3.25),
        ),
        (
            "layers[0].machine.Enabled.transitions[0].duration",
            Value::F64(0.75),
        ),
        (
            r#"layers[0].parameters["v.layers[0].\"速度\""]"#,
            Value::F64(0.625),
        ),
        ("layers[0].mask[0]", Value::String("Hand".into())),
    ] {
        editor
            .edit_field(id, AnimationLayers::ID.0, path, value)
            .unwrap();
    }
    editor.apply_selected_prefab().unwrap();
    write_flat(
        &f.0.join(BASE),
        base(|_, l| {
            reverse(l.layers[0].machine.as_mut().unwrap());
            l.layers[0].mask.reverse();
            l.layers[1].weight = 0.125;
            l.layers.reverse();
        }),
    );
    editor.revert_selected_prefab().unwrap();
    let layers = &read(&editor, id).1.layers;
    assert_eq!(layers[0].weight, 0.125);
    let layer = &layers[1];
    assert_eq!(layer.weight, 0.5);
    assert_eq!(layer.mask, ["Hand", "Head"]);
    assert_eq!(layer.parameters[PARAM], 0.625);
    let m = layer.machine.as_ref().unwrap();
    assert_eq!(m.states[2].speed, 3.25);
    assert_eq!(m.transitions[1].duration, 0.75);
}
#[test]
fn invalid_graph_dependency_blocks_before_write_and_allows_retry() {
    let (f, mut editor, id) = setup();
    editor
        .edit_field(
            id,
            AnimationState::ID.0,
            "machine.transitions[0].duration",
            Value::F64(0.75),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    let mut parent = EditorState::open(f.0.join(SECOND_SCENE)).unwrap();
    let root = parent
        .instantiate_prefab_file(Path::new(BASE), None)
        .unwrap();
    parent.save().unwrap();
    let source = read(&parent, root).0.clone();
    for case in 0..4 {
        let mut next = source.clone();
        let field = match case {
            0 => {
                next.machine
                    .transitions
                    .push(next.machine.transitions[0].clone());
                "machine"
            }
            1 => {
                next.machine.states[1].name = IDLE.into();
                "machine"
            }
            2 => {
                next.machine.transitions.remove(0);
                "machine"
            }
            _ => {
                next.parameters.clear();
                "parameters"
            }
        };
        parent
            .edit_field(
                root,
                AnimationState::ID.0,
                field,
                next.get_field(field).unwrap(),
            )
            .unwrap();
        let before = f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE, SECOND_SCENE, MANIFEST]);
        let draft = parent.world().world_data();
        let err = parent.apply_selected_prefab().unwrap_err();
        assert!(
            err.contains("leaf.prefab.json") && err.contains("动画图"),
            "{err}"
        );
        assert_eq!(
            before,
            f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE, SECOND_SCENE, MANIFEST])
        );
        assert_eq!(draft, parent.world().world_data());
        assert!(parent.undo().unwrap());
    }
    parent
        .edit_field(
            root,
            AnimationState::ID.0,
            "machine.states[1].speed",
            Value::F64(2.),
        )
        .unwrap();
    parent.apply_selected_prefab().unwrap();
    editor.revert_selected_prefab().unwrap();
    assert_eq!(read(&editor, id).0.machine.states[1].speed, 2.);
    assert_eq!(read(&editor, id).0.machine.transitions[0].duration, 0.75);
}
#[test]
fn graph_overrides_reject_numeric_indices_and_changed_layer_drivers() {
    let (f, mut editor, id) = setup();
    editor
        .edit_field(id, AnimationLayers::ID.0, "layers[1].speed", Value::F64(2.))
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(
        &f.0.join(BASE),
        base(|_, l| l.layers[1].machine = Some(machine())),
    );
    assert!(editor.revert_selected_prefab().is_err());
    for (component, path) in [
        (AnimationState::ID, "machine.states[0].speed"),
        (AnimationLayers::ID, "layers[0].weight"),
        (
            AnimationLayers::ID,
            r#"layers["machine:上身.A"].machine.Enabled.states[0].speed"#,
        ),
    ] {
        let entry = PrefabFieldOverride {
            source_id: EntityId::from_raw(SOURCE_ROOT),
            component,
            field_path: path.into(),
            value: Value::F64(0.5),
        };
        assert!(
            xgc_world::apply_prefab_overrides(
                &base(|_, _| {}),
                &[entry],
                &xgc_world::builtin_registry()
            )
            .is_err(),
            "{path}"
        );
    }
}
#[test]
fn explicit_reorder_replaces_only_ordered_list_and_can_resume_inheritance() {
    let (f, mut editor, id) = setup();
    let original = read(&editor, id).0.clone();
    let mut next = original.clone();
    next.machine.states.reverse();
    for (graph, count) in [(next, 1), (original, 0)] {
        editor
            .edit_field(
                id,
                AnimationState::ID.0,
                "machine",
                graph.get_field("machine").unwrap(),
            )
            .unwrap();
        editor.apply_selected_prefab().unwrap();
        let PrefabDefinition::Variant { overrides, .. } =
            xgc_store::load_prefab(&f.0.join(LEAF)).unwrap()
        else {
            unreachable!()
        };
        assert_eq!(overrides.len(), count);
        if count == 1 {
            assert_eq!(overrides[0].field_path, "machine.states");
        }
    }
}
