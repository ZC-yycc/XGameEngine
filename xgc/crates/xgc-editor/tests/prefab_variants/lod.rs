//! 交换来源 LOD 后，模型与最大距离必须仍指向正确的一行。用运行时的距离选择验证可见结果。
use super::*;
use xgc_world::{LodGroup, LodLevel};
const CUBE: &str = "builtin://cube";
const BALL: &str = "builtin://sphere";
const PLANE: &str = "builtin://plane";
const ROWS: [(&str, f32); 2] = [(CUBE, 8.), (BALL, 24.)];
fn group(rows: &[(&str, f32)]) -> LodGroup {
    LodGroup {
        levels: rows
            .iter()
            .map(|&(s, t)| LodLevel {
                model: s.into(),
                max_distance: t,
            })
            .collect(),
    }
}
fn base(rows: &[(&str, f32)]) -> WorldData {
    let mut data = base_asset([1.; 3], [1.; 3]);
    data.entities[0]
        .components
        .push(ComponentData::from_component(&group(rows)));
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

fn verify(editor: &EditorState, id: EntityId, rows: &[(&str, f32)]) {
    let world = editor.world();
    assert_eq!(
        world.get::<LodGroup>(world.key(id).unwrap()).unwrap(),
        &group(rows)
    );
}
#[test]
fn variant_distance_keeps_model_and_drives_selection_after_reorder() {
    let (f, mut editor, id) = setup();
    editor
        .edit_field(
            id,
            LodGroup::ID.0,
            "levels[0].max_distance",
            Value::F64(3.25),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(
        &f.0.join(BASE),
        base(&[(BALL, 24.), (CUBE, 8.), (PLANE, 0.)]),
    );
    let before = f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE]);
    editor.revert_selected_prefab().unwrap();
    let expected = [(BALL, 24.), (CUBE, 3.25), (PLANE, 0.)];
    verify(&editor, id, &expected);
    assert_eq!(before, f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE]));
    assert!(editor.undo().unwrap());
    verify(&editor, id, &[(CUBE, 3.25), (BALL, 24.)]);
    assert!(editor.redo().unwrap());
    editor.save().unwrap();
    let mut opened = EditorState::open(&f.0).unwrap();
    let root = opened
        .instantiate_prefab_file(Path::new(LEAF), None)
        .unwrap();
    verify(&opened, root, &expected);
    let w = opened.world();
    for (meters, model) in [(2., CUBE), (5., BALL), (25., PLANE)] {
        assert_eq!(
            w.model_at_distance(w.key(root).unwrap(), || meters, 1.),
            Some(model)
        );
    }
}

#[test]
fn variant_model_matches_exact_distance_across_reorder() {
    let (f, mut editor, id) = setup();
    editor
        .edit_field(
            id,
            LodGroup::ID.0,
            "levels[0].model",
            Value::String(PLANE.into()),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(&f.0.join(BASE), base(&[(BALL, 8.000001), (CUBE, 8.)]));
    editor.revert_selected_prefab().unwrap();
    verify(&editor, id, &[(BALL, 8.000001), (PLANE, 8.)]);
}
#[test]
fn variant_lod_ambiguity_blocks_shared_base_without_losing_drafts() {
    for (path, value, duplicate) in [
        (
            "levels[0].model",
            Value::String(PLANE.into()),
            [(CUBE, 8.), (BALL, 8.)],
        ),
        (
            "levels[0].max_distance",
            Value::F64(3.25),
            [(CUBE, 8.), (CUBE, 24.)],
        ),
    ] {
        let (f, mut editor, id) = setup();
        editor.edit_field(id, LodGroup::ID.0, path, value).unwrap();
        editor.apply_selected_prefab().unwrap();
        let mut parent = EditorState::open(f.0.join(SECOND_SCENE)).unwrap();
        let root = parent
            .instantiate_prefab_file(Path::new(BASE), None)
            .unwrap();
        parent.save().unwrap();
        parent
            .edit_field(
                root,
                LodGroup::ID.0,
                "levels",
                group(&duplicate).get_field("levels").unwrap(),
            )
            .unwrap();
        let before = f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE, SECOND_SCENE, MANIFEST]);
        let draft = parent.world().world_data();
        let err = parent.apply_selected_prefab().unwrap_err();
        assert!(
            err.contains("leaf.prefab.json") && err.contains("LOD"),
            "{err}"
        );
        assert_eq!(
            before,
            f.bytes([BASE, VARIANT, LEAF, FIRST_SCENE, SECOND_SCENE, MANIFEST])
        );
        assert_eq!(draft, parent.world().world_data());
        assert!(parent.undo().unwrap());
        parent
            .edit_field(
                root,
                LodGroup::ID.0,
                "levels",
                group(&[ROWS[1], ROWS[0]]).get_field("levels").unwrap(),
            )
            .unwrap();
        parent.apply_selected_prefab().unwrap();
        editor.revert_selected_prefab().unwrap();
    }
}
#[test]
fn variant_lod_reorder_keeps_whole_list_and_resumes_inheritance() {
    let (f, mut editor, id) = setup();
    for (rows, count) in [([ROWS[1], ROWS[0]], 1), (ROWS, 0)] {
        editor
            .edit_field(
                id,
                LodGroup::ID.0,
                "levels",
                group(&rows).get_field("levels").unwrap(),
            )
            .unwrap();
        editor.apply_selected_prefab().unwrap();
        let PrefabDefinition::Variant { overrides, .. } =
            xgc_store::load_prefab(&f.0.join(LEAF)).unwrap()
        else {
            unreachable!()
        };
        assert_eq!(overrides.len(), count);
        if count > 0 {
            assert_eq!(overrides[0].field_path, "levels");
        }
    }
}
#[test]
fn variant_lod_rejects_position_and_ill_formed_keys() {
    for field in [
        "levels[0].max_distance",
        r#"levels["distance:8.00000001"].model"#,
        r#"levels["model:builtin://cube"].model"#,
        r#"levels["single"].model"#,
    ] {
        let entry = PrefabFieldOverride {
            source_id: EntityId::from_raw(SOURCE_ROOT),
            component: LodGroup::ID,
            field_path: field.into(),
            value: if field.ends_with(".model") {
                Value::String(PLANE.into())
            } else {
                Value::F64(0.5)
            },
        };
        assert!(
            xgc_world::apply_prefab_overrides(
                &base(&ROWS),
                &[entry],
                &xgc_world::builtin_registry()
            )
            .is_err(),
            "{field}"
        );
    }
}
#[test]
fn variant_lod_whole_row_needs_both_model_and_distance() {
    let (f, mut editor, id) = setup();
    let desired = [(PLANE, 4.5), ROWS[1]];
    editor
        .edit_field(
            id,
            LodGroup::ID.0,
            "levels",
            group(&desired).get_field("levels").unwrap(),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(&f.0.join(BASE), base(&[ROWS[1], (CUBE, 9.)]));
    let draft = editor.world().world_data();
    assert!(editor.revert_selected_prefab().is_err());
    assert_eq!(editor.world().world_data(), draft);
    write_flat(&f.0.join(BASE), base(&[ROWS[1], ROWS[0]]));
    editor.revert_selected_prefab().unwrap();
    verify(&editor, id, &[ROWS[1], desired[0]]);
}
#[test]
fn variant_lod_distance_is_checked_even_for_a_single_unlimited_level() {
    let (f, mut editor, id) = setup();
    let only = [(BALL, -1.)];
    write_flat(&f.0.join(BASE), base(&only));
    editor.revert_selected_prefab().unwrap();
    editor
        .edit_field(
            id,
            LodGroup::ID.0,
            "levels[0].model",
            Value::String(PLANE.into()),
        )
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    write_flat(&f.0.join(BASE), base(&[(CUBE, 8.), (BALL, -1.)]));
    editor.revert_selected_prefab().unwrap();
    verify(&editor, id, &[(CUBE, 8.), (PLANE, -1.)]);
    write_flat(&f.0.join(BASE), base(&[(CUBE, 8.)]));
    assert!(editor.revert_selected_prefab().is_err());
}
