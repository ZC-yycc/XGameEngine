//! 快照保留显式开关，属性编辑仍按写入的数值联动。
use xgc_reflect::{Component, Value};
use xgc_world::{instantiate_prefab, Material, World};

#[test]
fn material_snapshot_preserves_both_flags_in_world_and_prefab() {
    for (metallic_override, roughness_override) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let original = Material {
            metallic: 0.8,
            roughness: 0.2,
            metallic_override,
            roughness_override,
            asset: "Materials/metal.mat".into(),
            ..Default::default()
        };
        let mut source = World::new();
        source.spawn((original.clone(),));
        let snapshot = source.world_data();
        let mut reversed = snapshot.clone();
        reversed.entities[0].components[0].fields.reverse();
        let mut mixed = snapshot.clone();
        // 金属度的开关排在数值之前，粗糙度的开关排在数值之后。
        mixed.entities[0].components[0]
            .fields
            .sort_by_key(|(name, _)| match name.as_str() {
                "metallic_override" => 0,
                "roughness" => 1,
                "metallic" => 2,
                _ => 3,
            });
        for data in [snapshot, reversed, mixed] {
            let mut world = World::new();
            world.restore_world_data(&data).unwrap();
            let id = data.entities[0].id;
            let instance =
                instantiate_prefab(&mut world, &data, Some("Prefabs/metal.json")).unwrap();
            assert_eq!(instance.len(), 1);
            assert_ne!(id, instance[0].1);
            for entity in [id, instance[0].1] {
                let key = world.key(entity).unwrap();
                assert_eq!(world.get::<Material>(key), Some(&original));
            }
        }
    }
}

#[test]
fn material_snapshot_only_overrides_linked_edits_for_supplied_flags() {
    for (flag, expected) in [
        ("metallic_override", (false, true)),
        ("roughness_override", (true, false)),
    ] {
        let mut value = Material::from_fields(&[
            (flag.into(), Value::Bool(false)),
            ("metallic".into(), Value::F64(0.8)),
            ("roughness".into(), Value::F64(0.2)),
        ])
        .unwrap();
        assert_eq!(
            (value.metallic_override, value.roughness_override),
            expected
        );
        value.set_field("metallic", &Value::F64(0.7)).unwrap();
        assert!(value.metallic_override);
        assert_eq!(value.roughness_override, expected.1);
        value.set_field("roughness", &Value::F64(0.65)).unwrap();
        assert!(value.roughness_override);
    }
    assert_eq!(Material::from_fields(&[]).unwrap(), Material::default());
}

#[test]
fn material_snapshot_rejects_the_first_invalid_field_in_input_order() {
    let wrong_type = ("roughness_override".into(), Value::F64(0.7));
    let unknown = ("unknown".into(), Value::Bool(true));
    let err = Material::from_fields(&[wrong_type.clone(), unknown.clone()]).unwrap_err();
    assert!(
        err.contains("roughness_override") && err.contains("bool"),
        "{err}"
    );
    let err = Material::from_fields(&[unknown, wrong_type]).unwrap_err();
    assert!(err.contains("unknown"), "{err}");
}
