//! 可序列化世界数据回归：世界 ↔ WorldData 往返、JSON 往返。

use xgc_world::{Name, Transform, Velocity, World};

fn build_world(count: i32) -> World {
    let mut world = World::new();
    for i in 0..count {
        world.spawn((
            Transform {
                position: [i as f32, 0.0, 0.0],
                ..Transform::default()
            },
            Velocity {
                linear: [0.0, 0.0, -1.0],
            },
            Name {
                value: format!("entity_{i}"),
            },
        ));
    }
    world
}

#[test]
fn world_data_roundtrip_preserves_ids_revisions_and_hash() {
    let world = build_world(100);
    let data = world.world_data();
    assert_eq!(data.entities.len(), 100);
    assert_eq!(data.next_id, 100);

    let mut restored = World::new();
    restored.restore_world_data(&data).unwrap();
    assert_eq!(restored.len(), 100);
    assert_eq!(restored.revision(), world.revision());
    assert_eq!(restored.state_hash(), world.state_hash());
    assert_eq!(restored.world_data(), data);
}

#[test]
fn world_data_json_roundtrip() {
    let world = build_world(10);
    let data = world.world_data();
    let json = serde_json::to_string_pretty(&data).unwrap();
    let decoded: xgc_world::WorldData = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, data);

    let mut restored = World::new();
    restored.restore_world_data(&decoded).unwrap();
    assert_eq!(restored.state_hash(), world.state_hash());
}

#[test]
fn bulk_restore_builds_each_component_once_before_unload() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use xgc_reflect::{Component, ComponentId, FieldDescriptor, Value};
    use xgc_world::{ComponentData, EntityData, WorldData};

    static COPIES: AtomicUsize = AtomicUsize::new(0);
    struct Marker;
    impl Clone for Marker {
        fn clone(&self) -> Self {
            COPIES.fetch_add(1, Ordering::Relaxed);
            Self
        }
    }
    impl Component for Marker {
        const ID: ComponentId = ComponentId(0xfff0);
        const NAME: &'static str = "test.marker";

        fn default_value() -> Self {
            Self
        }
        fn fields() -> Vec<FieldDescriptor> {
            vec![]
        }
        fn get_field(&self, _: &str) -> Option<Value> {
            None
        }
        fn set_field(&mut self, field: &str, _: &Value) -> Result<(), String> {
            Err(format!("未知字段 {field}"))
        }
    }

    let mut world = build_world(4);
    world.register_component::<Marker>();
    let old = world.entity_keys().map(|(_, key)| key).collect::<Vec<_>>();
    assert!(world.despawn(old[1]));
    let mut incoming = WorldData::default();
    for i in [17, 3, 25, 11, 1] {
        let mut entity = EntityData::new(xgc_base::EntityId::from_raw(i));
        entity
            .components
            .push(ComponentData::from_component(&Marker));
        if i % 3 != 0 {
            entity
                .components
                .push(ComponentData::from_component(&Transform::default()));
        }
        incoming.entities.push(entity);
    }
    let prior = world.state_hash();
    let mut broken = incoming.clone();
    broken.entities.last_mut().unwrap().components[0]
        .fields
        .push(("bad".into(), Value::Bool(true)));
    assert!(world
        .restore_world_data_with(&broken, |_| panic!("不能卸载"))
        .is_err());
    assert_eq!(world.state_hash(), prior);
    assert!(world.get::<Name>(old[0]).is_some());
    world
        .restore_world_data_with(&incoming, |previous| {
            assert_eq!(previous.state_hash(), prior);
        })
        .unwrap();
    assert_eq!(
        COPIES.load(Ordering::Relaxed),
        0,
        "整世界恢复不应逐行复制临时组件列"
    );
    assert_eq!(world.next_entity_id().raw(), 26);
    for key in old {
        assert_eq!(world.entity(key), None);
    }
    let ids = world
        .entity_keys()
        .map(|(id, key)| {
            assert!(world.get::<Marker>(key).is_some());
            assert_eq!(world.get::<Transform>(key).is_some(), id.raw() % 3 != 0);
            id.raw()
        })
        .collect::<Vec<_>>();
    assert_eq!(ids, [17, 3, 25, 11, 1]);
}
