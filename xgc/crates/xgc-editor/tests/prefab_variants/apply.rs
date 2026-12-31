//! 变体只更新本层，保持未编辑字段的继承。

use super::*;

#[test]
fn apply_changes_only_the_variant_and_can_resume_inheritance() {
    let fixture = Fixture::new();
    write_flat(&fixture.0.join(BASE), base_asset([1.0; 3], [1.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant(&fixture.0.join(VARIANT));
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap();
    editor.save().unwrap();
    let child = child_of(&editor, root);
    let saved = editor.world().world_data();
    editor
        .edit_field(child, Transform::ID.0, "scale", Value::Vec3([9.0; 3]))
        .unwrap();
    editor.select(Some(child));
    let draft = editor.world().world_data();
    let files = fixture.bytes(GUARDED);
    assert_eq!(editor.apply_selected_prefab().unwrap(), 2);
    for (i, path) in GUARDED.iter().enumerate() {
        if *path != VARIANT {
            assert_eq!(fs::read(fixture.0.join(path)).unwrap(), files[i], "{path}");
        }
    }
    let definition = xgc_store::load_prefab(&fixture.0.join(VARIANT)).unwrap();
    assert_eq!(
        definition,
        PrefabDefinition::Variant {
            structure: vec![],
            base: format!("guid://{BASE_GUID}"),
            overrides: vec![PrefabFieldOverride {
                source_id: EntityId::from_raw(SOURCE_CHILD),
                component: Transform::ID,
                field_path: "scale".into(),
                value: Value::Vec3([9.0; 3]),
            }],
        }
    );
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(editor.selected(), Some(child));
    assert!(editor.is_dirty());
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), saved);
    assert!(editor.redo().unwrap());
    assert_eq!(editor.world().world_data(), draft);

    editor
        .edit_field(child, Transform::ID.0, "scale", Value::Vec3([1.0; 3]))
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    assert_eq!(
        xgc_store::load_prefab(&fixture.0.join(VARIANT)).unwrap(),
        PrefabDefinition::Variant {
            structure: vec![],
            base: format!("guid://{BASE_GUID}"),
            overrides: vec![],
        }
    );
    write_flat(&fixture.0.join(BASE), base_asset([3.0; 3], [4.0; 3]));
    editor.revert_selected_prefab().unwrap();
    assert_eq!(editor.entity_scale(child), Some([4.0; 3]));
    assert_eq!(editor.entity_position(child), Some([3.0; 3]));
    assert_source(&editor, child, SOURCE_CHILD, false);
}

#[test]
fn apply_inherits_unchanged_nested_fields_and_preserves_override_addresses() {
    let fixture = Fixture::new();
    let baseline = |name: &str| {
        let mut world = base_asset([1.0; 3], [1.0; 3]);
        world.entities[0]
            .components
            .push(ComponentData::from_component(&Animator {
                events: vec![AnimEvent::new(name, 0.5)],
                ..Animator::default()
            }));
        world
    };
    write_flat(&fixture.0.join(BASE), baseline("step"));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant(&fixture.0.join(VARIANT));
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    write_variant_layer(&fixture.0.join(LEAF), VARIANT_GUID, Vec::new());
    write_meta(&fixture.0.join(LEAF_META), LEAF_GUID);
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(LEAF), Some([7.0; 3]))
        .unwrap();
    editor.save().unwrap();
    let before = fixture.bytes(GUARDED);
    editor
        .edit_field(root, Animator::ID.0, "events[0].time", Value::F64(1.25))
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    assert_eq!(fixture.bytes(GUARDED), before);
    let definition = xgc_store::load_prefab(&fixture.0.join(LEAF)).unwrap();
    assert_eq!(
        definition,
        PrefabDefinition::Variant {
            structure: vec![],
            base: format!("guid://{VARIANT_GUID}"),
            overrides: vec![PrefabFieldOverride {
                source_id: EntityId::from_raw(SOURCE_ROOT),
                component: Animator::ID,
                field_path: r#"events["single"].time"#.into(),
                value: Value::F64(1.25),
            }],
        }
    );
    write_flat(&fixture.0.join(BASE), baseline("run"));
    editor.revert_selected_prefab().unwrap();
    let animator = editor
        .world()
        .get::<Animator>(editor.world().key(root).unwrap())
        .unwrap();
    assert_eq!(animator.events, vec![AnimEvent::new("run", 1.25)]);
    assert_eq!(editor.entity_position(root), Some([7.0; 3]));
    assert_eq!(
        editor.entity_scale(child_of(&editor, root)),
        Some(VARIANT_SCALE)
    );
}

#[test]
fn apply_rejects_a_changed_base_even_when_the_variant_file_is_unchanged() {
    let fixture = Fixture::new();
    write_flat(&fixture.0.join(BASE), base_asset([1.0; 3], [1.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant(&fixture.0.join(VARIANT));
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap();
    editor.save().unwrap();
    let child = child_of(&editor, root);
    editor
        .edit_field(child, Transform::ID.0, "scale", Value::Vec3([5.0; 3]))
        .unwrap();
    let session = xgc_store::ProjectSession::open(&fixture.0).unwrap();
    let path = editor.path().unwrap();
    let plan = xgc_host::prefab::PrefabApply::prepare(
        Some(&session),
        Some(FIRST_SCENE),
        path,
        &fs::read(path).unwrap(),
        editor.world(),
        child,
    )
    .unwrap();
    write_flat(&fixture.0.join(BASE), base_asset([7.0; 3], [1.0; 3]));
    let original = fixture.bytes(GUARDED);
    let Err(message) = plan.commit(Some(&session), editor.world(), &mut []) else {
        panic!("预览过的直属基资产已变化，不能提交");
    };
    assert!(message.contains("基资产"), "{message}");
    assert_eq!(fixture.bytes(GUARDED), original);
}
