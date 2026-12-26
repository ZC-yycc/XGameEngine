//! 同一基资产在外层和内层各出现一次，不能把两份来源当成同一实体。
use super::*;
use serde_json::json;
use xgc_world::Velocity;

#[test]
fn project_composition() {
    exercise(true);
}

#[test]
fn standalone_composition() {
    exercise(false);
}

fn exercise(registered: bool) {
    let fixture = Fixture::new();
    let base = fixture.0.join(BASE);
    let path = fixture.0.join(VARIANT);
    write_flat(&base, base_asset([1.0; 3], [1.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let source = format!("guid://{BASE_GUID}");
    let mut file = json!({
        "format_version": xgc_store::PREFAB_FORMAT_VERSION, "kind":"prefab",
        "payload":{"form":"variant","base":source,"overrides":[],
        "structure":[{"op":"mount","nested":{"guid":source,"parent":"4","members":[["3","5"],["4","6"]]}}]}
    });
    fs::write(&path, file.to_string()).unwrap();
    let file_path = if registered {
        fixture.0.clone()
    } else {
        fs::remove_file(fixture.0.join(MANIFEST)).unwrap();
        fixture.0.join(FIRST_SCENE)
    };
    let mut editor = EditorState::open(&file_path).unwrap();
    let root = editor.instantiate_prefab_file(&path, None).unwrap();
    editor.save().unwrap();
    let child = child_of(&editor, root);
    let nested = child_of(&editor, child);
    let inner_child = child_of(&editor, nested);
    if registered {
        assert_source(&editor, inner_child, 6, false);
    }
    editor.select(Some(inner_child));
    editor.add_component(inner_child, Velocity::NAME).unwrap();
    editor
        .edit_field(inner_child, Transform::ID.0, "scale", Value::Vec3([2.0; 3]))
        .unwrap();
    assert_eq!(editor.apply_selected_prefab().unwrap(), 4);
    let original = fs::read(&path).unwrap();
    // 修改共享来源，两份都要继承位置，内层的缩放覆盖只影响这一次挂载。
    write_flat(&base, base_asset([7.0; 3], [4.0; 3]));
    editor
        .edit_field(inner_child, Transform::ID.0, "scale", Value::Vec3([5.0; 3]))
        .unwrap();
    assert!(editor
        .revert_prefab_field(inner_child, Transform::ID.0, "scale")
        .unwrap());
    assert_eq!(editor.entity_scale(inner_child), Some([2.0; 3]));
    assert_eq!(editor.revert_selected_prefab().unwrap(), 4);
    assert_eq!(editor.entity_position(inner_child), Some([7.0; 3]));
    assert_eq!(editor.entity_scale(child), Some([4.0; 3]));
    editor
        .remove_component(inner_child, Velocity::ID.0)
        .unwrap();
    editor
        .edit_field(nested, Parent::ID.0, "entity", Value::Entity(root.raw()))
        .unwrap();
    editor.apply_selected_prefab().unwrap();
    assert_ne!(fs::read(&path).unwrap(), original);
    editor.revert_selected_prefab().unwrap();
    let w = editor.world();
    assert_eq!(
        w.get::<Parent>(w.key(nested).unwrap()).unwrap().entity,
        root
    );
    assert!(w.get::<Velocity>(w.key(inner_child).unwrap()).is_none());
    let added = editor.spawn_entity("附着点").unwrap();
    editor.add_component(added, Parent::NAME).unwrap();
    editor
        .edit_field(
            added,
            Parent::ID.0,
            "entity",
            Value::Entity(inner_child.raw()),
        )
        .unwrap();
    editor.select(Some(root));
    assert_eq!(editor.apply_selected_prefab().unwrap(), 5);
    editor.save().unwrap();
    editor.select(Some(nested));
    editor.delete_selected().unwrap();
    assert!(editor.world().key(inner_child).is_none() && editor.world().key(added).is_none());
    editor.select(Some(root));
    assert_eq!(editor.apply_selected_prefab().unwrap(), 2);
    assert_eq!(editor.revert_selected_prefab().unwrap(), 2);
    assert_eq!(child_of(&editor, root), child);
    let draft = editor.world().world_data();
    let bytes = fs::read(fixture.0.join(FIRST_SCENE)).unwrap();
    file["payload"]["structure"][0]["nested"]["guid"] = json!(format!("guid://{VARIANT_GUID}"));
    fs::write(&path, file.to_string()).unwrap();
    assert!(editor
        .revert_selected_prefab()
        .unwrap_err()
        .contains("循环"));
    assert!(editor.apply_selected_prefab().is_err());
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(fs::read(fixture.0.join(FIRST_SCENE)).unwrap(), bytes);
}

#[test]
fn apply_attached_instance_issues_outer_ids_and_keeps_inner_guid() {
    let fixture = Fixture::new();
    let base = fixture.0.join(BASE);
    write_flat(&base, base_asset([1.0; 3], [1.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant(&fixture.0.join(VARIANT));
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap();
    editor.save().unwrap();
    let nested = editor
        .instantiate_prefab_file(&base, Some([8.0; 3]))
        .unwrap();
    let child = child_of(&editor, nested);
    editor.add_component(nested, Parent::NAME).unwrap();
    editor
        .edit_field(nested, Parent::ID.0, "entity", Value::Entity(root.raw()))
        .unwrap();
    editor.select(Some(root));
    let original = fs::read(&base).unwrap();
    let original_scene = fs::read(fixture.0.join(FIRST_SCENE)).unwrap();
    let before = editor.world().world_data();
    assert_eq!(editor.apply_selected_prefab().unwrap(), 4);
    assert_eq!(fs::read(&base).unwrap(), original);
    assert_eq!(
        fs::read(fixture.0.join(FIRST_SCENE)).unwrap(),
        original_scene
    );
    assert_eq!(
        load_project(&fixture.0.join(MANIFEST))
            .unwrap()
            .next_entity_id,
        16
    );
    assert_source(&editor, nested, 14, false);
    assert_source(&editor, child, 15, false);
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), before);
    assert!(editor.redo().unwrap());
    editor.save().unwrap();
    write_flat(&base, base_asset([6.0; 3], [5.0; 3]));
    let mut editor = EditorState::open(&fixture.0).unwrap();
    editor.select(Some(child));
    assert_eq!(editor.revert_selected_prefab().unwrap(), 4);
    assert_eq!(editor.entity_position(nested), Some([8.0; 3]));
    assert_eq!(editor.entity_position(child), Some([6.0; 3]));
    assert_source(&editor, child, 15, false);
}
