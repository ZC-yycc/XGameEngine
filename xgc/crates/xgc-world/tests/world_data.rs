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
fn cell_root_globals_are_derived_after_overlay_and_rebase() {
    use xgc_world::{GlobalTransform, Parent, WorldCell};
    let mut source = World::new();
    let root = Transform {
        position: [1.25, -2., 3.25],
        scale: [1., -2., 3.],
        rotation: [0., 0.6, 0., 0.8],
    };
    let parent = source.spawn((root, GlobalTransform::default()));
    let root_id = source.entity(parent).unwrap();
    let child = source.spawn((
        Transform::default(),
        GlobalTransform::from_local(&root),
        Parent { entity: root_id },
    ));
    let child_id = source.entity(child).unwrap();
    let mut live = World::new();
    let home = WorldCell { x: 73, z: -14 };
    let origin = WorldCell { x: 72, z: -13 };
    let staged = live.prepare_cell(home, source.world_data()).unwrap();
    let global = |w: &World, id| *w.get::<GlobalTransform>(w.key(id).unwrap()).unwrap();
    assert_eq!(
        global(staged.world(), root_id),
        GlobalTransform::from_local(&root)
    );
    assert_eq!(
        global(staged.world(), child_id),
        GlobalTransform::from_local(&root)
    );
    live.exchange_cells(origin, &[], vec![staged]).unwrap();
    let local = live.get::<Transform>(live.key(root_id).unwrap()).unwrap();
    assert_eq!(local.position, [129.25, -2., -124.75]);
    assert_eq!(global(&live, root_id), GlobalTransform::from_local(local));
    assert_eq!(global(&live, child_id), GlobalTransform::from_local(local));
    assert_eq!(
        live.get::<Transform>(live.key(child_id).unwrap())
            .unwrap()
            .position,
        [0.; 3]
    );
}

#[test]
fn cell_removal_preserves_swap_order_and_handle_reuse() {
    fn populate() -> World {
        let mut w = build_world(15);
        for i in 15..45 {
            let name = Name {
                value: format!("entity_{i}"),
            };
            if i % 2 == 0 {
                w.spawn((name,));
            } else {
                w.spawn((name, Transform::default()));
            }
        }
        w
    }
    let mut bulk = populate();
    let mut single = populate();
    let origin = xgc_world::WorldCell::ZERO;
    let keys: Vec<_> = bulk.entity_keys().collect();
    // 1、14、13 先后占用同一行，另外两个原型也同时发生交换。
    let remove = [1, 16, 15, 14, 44, 43, 13, 20, 27, 4, 17, 8, 33, 25, 6].map(|i| keys[i]);
    let before = bulk.world_data();
    assert!(bulk
        .exchange_cells(origin, &[keys[3], keys[3]], vec![])
        .is_err());
    let incoming = build_world(2).world_data();
    let cells = (0..2)
        .map(|_| single.prepare_cell(origin, incoming.clone()).unwrap())
        .collect();
    let mut empty = single.empty_with_same_components();
    assert!(empty.exchange_cells(origin, &[], cells).is_err());
    assert!(empty.is_empty());
    assert_eq!(bulk.world_data(), before);

    for &(_, key) in &remove {
        assert!(single.despawn(key));
    }
    bulk.exchange_cells(origin, &remove, vec![]).unwrap();
    assert!(bulk.exchange_cells(origin, &remove, vec![]).is_err());
    for i in 0..remove.len() {
        let name = Name {
            value: format!("reuse_{i}"),
        };
        assert_eq!(single.spawn((name.clone(),)), bulk.spawn((name,)));
    }
    let order = |w: &World| {
        let mut rows = Vec::new();
        w.for_each::<Name>(|key, name| rows.push((key, name.value.clone())));
        rows
    };
    assert_eq!(order(&bulk), order(&single));
    assert_eq!(bulk.hierarchy_epoch(), single.hierarchy_epoch());
    assert_eq!(bulk.revision(), single.revision());
    assert_eq!(bulk.world_data(), single.world_data());
    assert_eq!(bulk.state_hash(), single.state_hash());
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

    let mut target = world.empty_with_same_components();
    let origin = xgc_world::WorldCell::ZERO;
    let cell = target.prepare_cell(origin, incoming).unwrap();
    let exchange = target.exchange_cells(origin, &[], vec![cell]).unwrap();
    assert_eq!(exchange.added, [target.entity_keys().collect::<Vec<_>>()]);
    let actual = target
        .entity_keys()
        .map(|(id, key)| {
            assert!(target.get::<Marker>(key).is_some());
            assert_eq!(target.get::<Transform>(key).is_some(), id.raw() % 3 != 0);
            id.raw()
        })
        .collect::<Vec<_>>();
    assert_eq!(actual, ids);
    assert_eq!(COPIES.load(Ordering::Relaxed), 0, "分区装配不能逐行克隆");
}

#[test]
fn export_reads_each_layout_once_without_cloning_component_rows() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use xgc_reflect::{Component, ComponentId, FieldDescriptor, FieldType, Value};

    static COPIES: AtomicUsize = AtomicUsize::new(0);
    static LAYOUTS: AtomicUsize = AtomicUsize::new(0);
    struct Label(u32);
    impl Clone for Label {
        fn clone(&self) -> Self {
            COPIES.fetch_add(1, Ordering::Relaxed);
            Self(self.0)
        }
    }
    impl Component for Label {
        const ID: ComponentId = ComponentId(0xfff1);
        const NAME: &'static str = "test.label";
        fn default_value() -> Self {
            Self(0)
        }
        fn fields() -> Vec<FieldDescriptor> {
            LAYOUTS.fetch_add(1, Ordering::Relaxed);
            vec![FieldDescriptor::new("label", FieldType::U32, Value::I64(0))]
        }
        fn state_fields() -> Vec<FieldDescriptor> {
            // 作者字段要保存，但不进状态哈希。
            Vec::new()
        }
        fn get_field(&self, field: &str) -> Option<Value> {
            (field == "label").then_some(Value::I64(self.0.into()))
        }
    }

    let mut world = World::new();
    let removed = world.spawn((Label(0),));
    for i in 1..=15 {
        if i % 2 == 0 {
            world.spawn((Label(i), Transform::default()));
        } else {
            world.spawn((Label(i),));
        }
    }
    // 交换删除再复用槽位，使实体 ID、列行号和句柄顺序各不相同。
    assert!(world.despawn(removed));
    world.spawn((Label(16),));
    let data = world.world_data();
    assert_eq!(data.entities.len(), 16);
    let bulk = (
        COPIES.load(Ordering::Relaxed),
        LAYOUTS.load(Ordering::Relaxed),
    );
    for (i, entity) in data.entities.iter().enumerate() {
        assert_eq!(entity.id.raw(), i as u64 + 1);
        let label = entity.components.last().unwrap();
        assert_eq!(label.component, Label::ID);
        assert_eq!(label.fields, [("label".into(), Value::I64(i as i64 + 1))]);
        assert_eq!(world.entity_data(entity.id).as_ref(), Some(entity));
    }
    assert_eq!(bulk, (0, 2), "整世界导出的组件复制次数与字段布局读取次数");
    assert_eq!(COPIES.load(Ordering::Relaxed), 0, "单行导出也不应复制列");
}
