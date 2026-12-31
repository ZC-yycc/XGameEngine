//! 走编辑器写回与多层解析，基底改序不能让覆盖落到相邻事件。
use super::*;

const LAND: &str = "落地[\"A\"]\\B";
const ROWS: [(&str, f32); 2] = [(LAND, 0.125), ("Jump", 0.25)];

fn animator(rows: &[(&str, f32)]) -> Animator {
    Animator {
        events: rows
            .iter()
            .map(|&(name, t)| AnimEvent::new(name, t))
            .collect(),
        ..Default::default()
    }
}

fn base(rows: &[(&str, f32)]) -> WorldData {
    let mut data = base_asset([1.; 3], [1.; 3]);
    data.entities[0]
        .components
        .push(ComponentData::from_component(&animator(rows)));
    data
}

fn setup() -> (Fixture, EditorState, EntityId) {
    let f = Fixture::new();
    write_flat(&f.0.join(BASE), base(&ROWS));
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

fn verify(editor: &EditorState, id: EntityId, expected: &[(&str, f32)]) {
    let w = editor.world();
    assert_eq!(
        w.get::<Animator>(w.key(id).unwrap()).unwrap().events,
        animator(expected).events
    );
}

#[test]
fn event_override_time_follows_name_across_reorder_and_insert() {
    let (f, mut editor, id) = setup();
    editor
        .edit_field(id, Animator::ID.0, "events[0].time", Value::F64(0.75))
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(
        &f.0.join(BASE),
        base(&[("Jump", 0.25), ("Slide", 0.5), (LAND, 0.125)]),
    );
    let before = f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE]);
    editor.revert_selected_prefab().unwrap();
    verify(&editor, id, &[("Jump", 0.25), ("Slide", 0.5), (LAND, 0.75)]);
    assert_eq!(f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE]), before);
    assert!(editor.undo().unwrap());
    verify(&editor, id, &[(LAND, 0.75), ("Jump", 0.25)]);
    assert!(editor.redo().unwrap());
    editor.save().unwrap();
    let mut reopened = EditorState::open(&f.0).unwrap();
    let new = reopened
        .instantiate_prefab_file(Path::new(LEAF), None)
        .unwrap();
    verify(
        &reopened,
        new,
        &[("Jump", 0.25), ("Slide", 0.5), (LAND, 0.75)],
    );
}

#[test]
fn event_override_name_uses_exact_time() {
    let (f, mut editor, id) = setup();
    editor
        .edit_field(
            id,
            Animator::ID.0,
            "events[0].name",
            Value::String("踏切".into()),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(
        &f.0.join(BASE),
        base(&[("Near", 0.1250001), ("Hit", 0.125)]),
    );
    editor.revert_selected_prefab().unwrap();
    verify(&editor, id, &[("Near", 0.1250001), ("踏切", 0.125)]);
}

#[test]
fn event_override_ambiguous_dependency_blocks_apply_without_writes() {
    let (f, mut editor, id) = setup();
    editor
        .edit_field(id, Animator::ID.0, "events[0].time", Value::F64(0.75))
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    let mut parent = EditorState::open(f.0.join(SECOND_SCENE)).unwrap();
    let root = parent
        .instantiate_prefab_file(Path::new(BASE), None)
        .unwrap();
    parent.save().unwrap();
    parent
        .edit_field(
            root,
            Animator::ID.0,
            "events[1].name",
            Value::String(LAND.into()),
        )
        .unwrap();
    let before = f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE, SECOND_SCENE, MANIFEST]);
    let draft = parent.world().world_data();
    let err = parent.apply_selected_prefab().unwrap_err();
    assert!(
        err.contains("leaf.prefab.json") && err.contains("事件"),
        "{err}"
    );
    assert_eq!(
        f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE, SECOND_SCENE, MANIFEST]),
        before
    );
    assert_eq!(draft, parent.world().world_data());
    assert!(parent.undo().unwrap());
    parent
        .edit_field(
            root,
            Animator::ID.0,
            "events",
            animator(&[ROWS[1], ROWS[0]]).get_field("events").unwrap(),
        )
        .unwrap();
    parent.apply_selected_prefab().unwrap();
    editor.revert_selected_prefab().unwrap();
    verify(&editor, id, &[("Jump", 0.25), (LAND, 0.75)]);
}

#[test]
fn event_override_explicit_reorder_cannot_swap_back_when_parent_also_reorders() {
    let (f, mut editor, id) = setup();
    let moved = [ROWS[1], ROWS[0]];
    editor
        .edit_field(
            id,
            Animator::ID.0,
            "events",
            animator(&moved).get_field("events").unwrap(),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(&f.0.join(BASE), base(&moved));
    editor.revert_selected_prefab().unwrap();
    verify(&editor, id, &moved);
}

#[test]
fn event_override_pair_requires_both_values_and_inherits_neighbors() {
    let (f, mut editor, id) = setup();
    let next = [("Fire", 0.5), ROWS[1]];
    editor
        .edit_field(
            id,
            Animator::ID.0,
            "events",
            animator(&next).get_field("events").unwrap(),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(&f.0.join(BASE), base(&[("Other", 0.625), ROWS[0]]));
    editor.revert_selected_prefab().unwrap();
    verify(&editor, id, &[("Other", 0.625), next[0]]);
    write_flat(&f.0.join(BASE), base(&[(LAND, 0.2), ("Other", 0.125)]));
    let before = editor.world().world_data();
    assert!(editor.revert_selected_prefab().is_err());
    assert!(editor.world().world_data() == before);
}

#[test]
fn event_override_paths_reject_positional_ambiguous_and_overlapping_targets() {
    use xgc_world::{apply_prefab_overrides, builtin_registry};
    let original = base(&ROWS);
    let edit = |field: &str, value: Value| PrefabFieldOverride {
        source_id: EntityId::from_raw(SOURCE_ROOT),
        component: Animator::ID,
        field_path: field.into(),
        value,
    };
    let apply =
        |rows: &[PrefabFieldOverride]| apply_prefab_overrides(&original, rows, &builtin_registry());
    let time = edit(r#"events["name:Jump"].time"#, Value::F64(0.625));
    assert!(apply(std::slice::from_ref(&time)).is_ok());
    for field in [
        "events[0].time",
        r#"events["single"].time"#,
        r#"events["name:Missing"].time"#,
        r#"events["time:0.25"].time"#,
    ] {
        assert!(apply(&[edit(field, Value::F64(0.5))]).is_err(), "{field}");
    }
    for field in [
        r#"events["time:0.2500000001"].name"#,
        r#"events["time:NaN"].name"#,
        r#"events["time:0.1250001"].name"#,
    ] {
        assert!(
            apply(&[edit(field, Value::String("Other".into()))]).is_err(),
            "{field}"
        );
    }
    let Value::List(mut events) = animator(&ROWS).get_field("events").unwrap() else {
        unreachable!()
    };
    let overlap = edit(r#"events["pair:0.25:Jump"]"#, events.pop().unwrap());
    assert!(apply(&[time, overlap]).unwrap_err().contains("重叠"));
}

#[test]
fn event_override_uses_original_table_and_can_resume_inheritance() {
    let (f, mut editor, id) = setup();
    let desired = [(LAND, 0.25), ("Takeoff", 0.25)];
    editor
        .edit_field(
            id,
            Animator::ID.0,
            "events",
            animator(&desired).get_field("events").unwrap(),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    editor.revert_selected_prefab().unwrap();
    verify(&editor, id, &desired);
    editor
        .edit_field(
            id,
            Animator::ID.0,
            "events",
            animator(&ROWS).get_field("events").unwrap(),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    let PrefabDefinition::Variant { overrides, .. } =
        xgc_store::load_prefab(&f.0.join(LEAF)).unwrap()
    else {
        unreachable!()
    };
    assert!(overrides.is_empty());
}
