//! 同一组实体通过文档和逐行入口，验证复用缓冲不会把前一行带到下一行。
use xgc_base::EntityId;
use xgc_store::{
    decode_world_json, encode_world, restore_world_binary, restore_world_json, WORLD_FORMAT_VERSION,
};
use xgc_world::{EntityData, Material, Name, Script, Transform, World, WorldData};

fn fixture() -> WorldData {
    let mut world = World::new();
    for name in ["含\\转义与换行\n", "", "短名"] {
        world.spawn((
            Name { value: name.into() },
            Transform::default(),
            Material {
                metallic: 0.75,
                ..Default::default()
            },
        ));
    }
    world.spawn((Script {
        paths: vec!["a.lua".into(), "b.lua".into()],
    },));
    world.spawn((Name {
        value: "末行".into(),
    },));
    let mut data = world.world_data();
    data.entities
        .push(EntityData::new(EntityId::from_raw(u64::MAX - 1)));
    data.next_id = u64::MAX;
    data.revision = 97;
    data.environment.ambient = [0.2, 0.3, 0.4];
    data
}

fn document(data: &WorldData) -> String {
    // 包络的版本故意放在末尾，强制先暂存全部行。
    format!(
        r#"{{"payload":{},"kind":"world","format_version":{WORLD_FORMAT_VERSION}}}"#,
        serde_json::to_string(data).unwrap()
    )
}

#[test]
fn row_buffers_preserve_layout_changes_ids_and_environment() {
    let mut data = fixture();
    data.entities[1].components.reverse();
    let text = document(&data).replace(r#""id":"0""#, r#""id":"\u0030""#);
    assert!(text.contains(r#"\u0030"#));
    let mut expected = World::new();
    expected
        .restore_world_data(&decode_world_json(text.as_bytes()).unwrap())
        .unwrap();
    let mut world = World::new();
    let stale = world.spawn((Name::default(),));
    restore_world_json(&mut world, &text).unwrap();
    assert!(world.entity(stale).is_none());
    assert_eq!(world.world_data(), expected.world_data());
    let bytes = encode_world(&data).unwrap();
    restore_world_binary(&mut world, &bytes).unwrap();
    assert_eq!(world.world_data(), expected.world_data());
    assert_eq!(world.state_hash(), expected.state_hash());
}

#[test]
fn errors_after_good_rows_never_commit_a_partial_world() {
    let mut world = World::new();
    let key = world.spawn((Name {
        value: "原世界".into(),
    },));
    let before = world.world_data();
    let data = fixture();
    let text = document(&data);
    let mut missing = serde_json::to_value(&data).unwrap();
    missing["entities"][1]
        .as_object_mut()
        .unwrap()
        .remove("revision");
    for bad in [
        format!("{text} []"),
        text.replace(r#""kind":"world""#, r#""kind":"journal""#),
        text.replace(
            &format!(r#""format_version":{WORLD_FORMAT_VERSION}"#),
            r#""format_version":0"#,
        ),
        text.replace(r#""entities":["#, r#""entities":[],"entities":["#),
        text.replace(r#""id":"1""#, r#""id":"0""#),
        text.replace(r#""id":"1""#, r#""id":1"#),
        text.replace(&serde_json::to_string(&data).unwrap(), &missing.to_string()),
    ] {
        assert!(restore_world_json(&mut world, &bad).is_err(), "{bad}");
        assert_eq!(world.world_data(), before);
        assert_eq!(world.entity(key), Some(before.entities[0].id));
    }
    let bytes = encode_world(&data).unwrap();
    let mut trailing = bytes.clone();
    trailing.push(1);
    let mut invalid = bytes.clone();
    let start = invalid
        .windows("末行".len())
        .position(|s| s == "末行".as_bytes())
        .unwrap();
    invalid[start] = 0xff;
    for bad in [&bytes[..bytes.len() - 1], &trailing, &invalid] {
        assert!(restore_world_binary(&mut world, bad).is_err());
        assert_eq!(world.world_data(), before);
        assert_eq!(world.entity(key), Some(before.entities[0].id));
    }

    let mut duplicate = data;
    let fields = &mut duplicate.entities[2].components[1].fields;
    fields.push(fields[0].clone());
    assert!(restore_world_json(&mut world, &document(&duplicate))
        .unwrap_err()
        .contains("字段重复"));
    assert!(
        restore_world_binary(&mut world, &encode_world(&duplicate).unwrap())
            .unwrap_err()
            .contains("字段重复")
    );
    assert_eq!(world.world_data(), before);
    assert_eq!(world.entity(key), Some(before.entities[0].id));
}

#[test]
fn ignoring_a_row_error_cannot_publish_columns_of_different_lengths() {
    let mut world = World::new();
    let mut data = fixture();
    let fields = &mut data.entities[1].components[1].fields;
    fields.push(fields[0].clone());
    let result = world.restore_world_from(
        2,
        |push| {
            push(&data.entities[0])?;
            assert!(push(&data.entities[1]).is_err());
            assert!(push(&data.entities[2]).is_err());
            Ok(WorldData::default().with_entities(()))
        },
        |_| panic!("失败时不能卸载旧世界"),
    );
    assert!(result.is_err());
    assert!(world.is_empty());
}

#[test]
fn large_world_reports_the_first_bad_row_without_publishing_earlier_batches() {
    let mut original = World::new();
    let key = original.spawn((Name {
        value: "保留".into(),
    },));
    let before = original.world_data();
    let mut data = WorldData::default();
    let mut entity = fixture().entities.remove(0);
    for n in 0..8192 {
        entity.id = EntityId::from_raw(n);
        data.entities.push(entity.clone());
    }
    let text = document(&data);
    let mut restored = World::new();
    restore_world_json(&mut restored, &text).unwrap();
    let mut expected = World::new();
    expected.restore_world_data(&data).unwrap();
    assert_eq!(restored.world_data(), expected.world_data());
    assert_eq!(restored.state_hash(), expected.state_hash());

    data.entities[2048].id = data.entities[0].id;
    data.entities[3072].components[0].fields[0].0 = "bad".into();
    let bad = document(&data);
    let error = restore_world_json(&mut original, &bad).unwrap_err();
    assert!(
        error.contains("第 2049 个实体") && error.contains("ID 已被占用"),
        "{error}"
    );
    assert_eq!(original.world_data(), before);
    assert_eq!(original.entity(key), Some(before.entities[0].id));

    // 文件版本比实体错误优先，不能因为后台线程还没走到尾部就换了诊断。
    let obsolete = bad.replace(
        &format!(r#""format_version":{WORLD_FORMAT_VERSION}"#),
        r#""format_version":0"#,
    );
    let error = restore_world_json(&mut original, &obsolete).unwrap_err();
    assert!(error.contains("格式版本 0 不受支持"), "{error}");
    let syntax = bad.replacen(r#""id":"2050""#, r#""id":}"#, 1);
    let error = restore_world_json(&mut original, &syntax).unwrap_err();
    assert!(
        error.contains("第 2049 个实体") && error.contains("ID 已被占用"),
        "{error}"
    );

    data.entities[2048].id = EntityId::from_raw(2048);
    let bad = document(&data).replacen(r#""id":"4096""#, r#""id":4096"#, 1);
    let error = restore_world_json(&mut original, &bad).unwrap_err();
    assert!(
        error.contains("第 3073 个实体") && error.contains("bad"),
        "{error}"
    );
    assert_eq!(original.world_data(), before);
    data.entities[3072].components = data.entities[0].components.clone();
    let bad = document(&data).replacen(r#""id":"4096""#, r#""id":4096"#, 1);
    let error = restore_world_json(&mut original, &bad).unwrap_err();
    assert!(error.contains("第 4097 个实体"), "{error}");
    assert_eq!(original.world_data(), before);
}

#[test]
fn reordered_columns_and_late_id_inversions_keep_every_row_aligned() {
    let mut source = World::new();
    for i in 0..8 {
        source.spawn((
            Name {
                value: format!("实体 {i}"),
            },
            Transform {
                position: [i as f32, 0., 0.],
                ..Default::default()
            },
            Material {
                metallic: i as f32 * 0.1,
                ..Default::default()
            },
        ));
    }
    let mut data = source.world_data();
    let mut expected = World::new();
    expected.restore_world_data(&data).unwrap();
    data.entities[0].components.reverse();
    data.entities[1].components.rotate_left(1);
    data.entities.swap(4, 6);
    data.entities[6].components.rotate_right(1);
    let mut world = World::new();
    for binary in [false, true] {
        let load = |world: &mut World, data: &WorldData| {
            if binary {
                restore_world_binary(world, &encode_world(data).unwrap())
            } else {
                restore_world_json(world, &document(data))
            }
        };
        load(&mut world, &data).unwrap();
        assert_eq!(world.world_data(), expected.world_data());
        let mut invalid = data.clone();
        // 第一次逆序之后再碰到前缀里的 ID，不能只从发生逆序的地方开始查重。
        invalid.entities[7].id = invalid.entities[1].id;
        assert!(load(&mut world, &invalid)
            .unwrap_err()
            .contains("ID 已被占用"));
        assert_eq!(world.world_data(), expected.world_data());
        let mut duplicate = data.clone();
        duplicate.entities[4].components[1].component =
            duplicate.entities[4].components[0].component;
        assert!(load(&mut world, &duplicate)
            .unwrap_err()
            .contains("组件重复"));
        assert_eq!(world.world_data(), expected.world_data());
    }
}
