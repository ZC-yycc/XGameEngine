//! 同布局实体省去重复字段，逐行恢复与完整文档必须看到同一组值。
use xgc_base::EntityId;
use xgc_store::{decode_world, encode_world, restore_world_binary};
use xgc_world::{ComponentData, ComponentId, EntityData, Name, Transform, Value, World, WorldData};

fn repeated(count: usize) -> WorldData {
    let mut world = World::new();
    for i in 0..count {
        world.spawn((
            Transform {
                position: [i as f32, 1., 2.],
                ..Default::default()
            },
            Name {
                value: "同一网格".into(),
            },
        ));
    }
    world.world_data()
}

#[test]
fn same_layout_uses_changed_values_and_restarts_each_block() {
    let data = repeated(67);
    let bytes = encode_world(&data).unwrap();
    let header = encode_world(&WorldData::default()).unwrap().len();
    let first = encode_world(&repeated(1)).unwrap().len() - header;
    // 三个块首，其他行仅保留身份、修订号、掩码和位置值。
    assert!(
        bytes.len() <= header + 3 * first + 64 * (20 + 25),
        "{} bytes",
        bytes.len()
    );
    assert_eq!(decode_world(&bytes).unwrap(), data);
    let mut actual = World::new();
    restore_world_binary(&mut actual, &bytes).unwrap();
    assert_eq!(actual.world_data(), data);
    assert_eq!(encode_world(&actual.world_data()).unwrap(), bytes);
}

#[test]
fn changed_layout_and_signed_zeros_are_not_lost() {
    let mut data = repeated(8);
    for entity in &mut data.entities {
        let fields = &mut entity.components[0].fields;
        fields[0].1 = Value::Vec3([0.0, 1.0, 2.0]);
        fields[1].1 = Value::Quat([0., 0., 0., 1.]);
        fields[2].1 = Value::F64(0.0);
    }
    let fields = &mut data.entities[1].components[0].fields;
    fields[0].1 = Value::Vec3([-0.0, 1., 2.]);
    fields[1].1 = Value::Quat([0., 0., -0., 1.]);
    fields[2].1 = Value::F64(-0.0);
    data.entities[3].components[0].fields.reverse();
    data.entities[4].components.reverse();
    data.entities[5].components[0].fields[0].0 = "另一字段".into();
    data.entities[6].components[0].fields[0].1 = Value::List(vec![Value::F64(1.0 + f64::EPSILON)]);
    let bytes = encode_world(&data).unwrap();
    let decoded = decode_world(&bytes).unwrap();
    assert_eq!(decoded, data);
    assert_eq!(
        serde_json::to_vec(&decoded).unwrap(),
        serde_json::to_vec(&data).unwrap()
    );
    assert_eq!(encode_world(&decoded).unwrap(), bytes);
}

#[test]
fn invalid_inheritance_never_replaces_the_old_world() {
    let mut world = World::new();
    let key = world.spawn((Name::default(),));
    let before = world.world_data();
    let bytes = encode_world(&repeated(33)).unwrap();
    let start = encode_world(&WorldData::default()).unwrap().len();
    let second = encode_world(&repeated(1)).unwrap().len();
    let next_block = encode_world(&repeated(32)).unwrap().len();
    for (offset, mask) in [
        (start, 0x8000_0000_u32),
        (second, 0x8000_0010),
        (next_block, 0x8000_0000),
    ] {
        let mut invalid = bytes.clone();
        invalid[offset + 16..offset + 20].copy_from_slice(&mask.to_le_bytes());
        assert!(decode_world(&invalid).is_err());
        assert!(restore_world_binary(&mut world, &invalid).is_err());
        assert_eq!(world.world_data(), before);
        assert_eq!(world.entity(key), Some(before.entities[0].id));
    }
}

#[test]
fn layouts_wider_than_the_mask_always_round_trip() {
    for n in [0, 1, 31, 32, 96] {
        let mut data = WorldData::default();
        for id in 0..3 {
            let mut entity = EntityData::new(EntityId::from_raw(id));
            entity.components.push(ComponentData {
                component: ComponentId(123),
                fields: (0..n)
                    .map(|i| (format!("v{i}"), Value::Bool(i + 1 == n && id == 1)))
                    .collect(),
            });
            data.entities.push(entity);
        }
        let bytes = encode_world(&data).unwrap();
        assert_eq!(decode_world(&bytes).unwrap(), data);
    }
}
