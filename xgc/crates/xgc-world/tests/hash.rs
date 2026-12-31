//! 状态哈希只认运行时字段。以新建世界的完整计算对照缓存，覆盖不推进版本的写入。

use xgc_world::{AnimEvent, Animator, Command, Component, Transform, Value, Velocity, World};

#[test]
fn column_order_survives_spawn_and_snapshot_restore() {
    let mut a = World::new();
    let mut b = World::new();
    let key = a.spawn((
        Velocity::default(),
        Animator::default(),
        Transform::default(),
    ));
    b.spawn((
        Transform::default(),
        Animator::default(),
        Velocity::default(),
    ));
    let mut expected = vec![Transform::ID, Velocity::ID, Animator::ID];
    expected.sort();
    let entity = a.entity(key).unwrap();
    let snapshot = a.snapshot();
    assert_eq!(snapshot.entities()[0].component_ids(), expected);
    assert_eq!(a.state_hash(), b.state_hash());
    let mut restored = World::new();
    restored.restore_snapshot(&snapshot).unwrap();
    assert_eq!(
        restored.capture_entity(entity).unwrap().component_ids(),
        expected
    );
    assert_eq!(restored.state_hash(), a.state_hash());
}

#[test]
fn animation_events_are_authoring_data_not_state() {
    let mut world = World::new();
    let key = world.spawn((Transform::default(), Animator::default()));
    let entity = world.entity(key).unwrap();
    let before = world.state_hash();

    let animator = world.get_mut::<Animator>(key).unwrap();
    animator.events.push(AnimEvent::new("footstep", 0.5));

    assert_eq!(
        world.state_hash(),
        before,
        "只改作者事件表不能让验收参考哈希漂移"
    );

    let data = world.world_data();
    let animator = data.entities[0]
        .components
        .iter()
        .find(|component| component.component == Animator::ID)
        .expect("实体应携带 Animator");
    assert!(
        animator.fields.iter().any(|(name, _)| name == "events"),
        "非空事件表必须写入 WorldData，否则重新加载后事件会丢失"
    );

    let mut restored = World::new();
    restored.restore_world_data(&data).unwrap();
    let key = restored.key(entity).expect("实体应恢复");
    assert_eq!(restored.get::<Animator>(key).unwrap().events.len(), 1);
    assert_eq!(restored.state_hash(), before);
}

#[test]
fn hashing_while_writes_are_detached_only_sees_remaining_columns() {
    for prime in [false, true] {
        let mut world = World::new();
        let key = world.spawn((Transform::default(), Velocity::default()));
        let mut visible = World::new();
        visible.spawn((Velocity::default(),));
        if prime {
            let _ = world.state_hash();
        }
        let mut writes = world.extract_writes(&[Transform::ID]);
        assert_eq!(world.state_hash(), visible.state_hash());
        writes.get_mut::<Transform>(key).unwrap().position[2] = 5.0;
        world.restore_writes(writes);
        let mut expected = World::new();
        expected.spawn((
            Transform {
                position: [0.0, 0.0, 5.0],
                ..Transform::default()
            },
            Velocity::default(),
        ));
        assert_eq!(world.state_hash(), expected.state_hash());
    }
}

fn check_change(world: &World, before: u64) -> u64 {
    let hash = world.state_hash();
    assert_ne!(hash, before);
    let mut fresh = World::new();
    fresh.restore_world_data(&world.world_data()).unwrap();
    assert_eq!(hash, fresh.state_hash());
    assert_eq!(hash, world.state_hash());
    hash
}

#[test]
fn every_column_write_invalidates_even_without_a_revision_change() {
    let mut world = World::new();
    let empty = world.state_hash();
    let key = world.spawn((Transform::default(), Velocity::default()));
    let entity = world.entity(key).unwrap();
    let a = check_change(&world, empty);
    let other = world.spawn((Velocity::default(),));
    let b = check_change(&world, a);
    let initial = world.snapshot();
    let rev = world.revision();

    world.get_mut::<Velocity>(key).unwrap().linear[0] = 1.0;
    let c = check_change(&world, b);
    world.for_each_mut::<Velocity>(|_, v| v.linear[1] = 2.0);
    let d = check_change(&world, c);
    world.par_for_each2_mut::<Velocity, Transform>(2, |_, v, t| t.position = v.linear);
    let e = check_change(&world, d);
    assert_eq!(world.revision(), rev);

    let mut writes = world.extract_writes(&[Velocity::ID]);
    writes.get_mut::<Velocity>(other).unwrap().linear[2] = 4.0;
    world.restore_writes(writes);
    check_change(&world, e);
    assert_eq!(world.revision(), rev);
    world.restore_snapshot(&initial).unwrap();
    assert_eq!(world.revision(), rev);
    assert_eq!(world.state_hash(), b);

    let baseline = world.world_data();
    world
        .set_field(entity, Velocity::ID, "linear", &Value::Vec3([3.0; 3]))
        .unwrap();
    let f = check_change(&world, b);
    assert!(world
        .try_apply_batch_set_fields(&[Command::SetField {
            entity,
            component: Velocity::ID,
            field: "linear".into(),
            value: Value::Vec3([7.0; 3]),
        }])
        .unwrap());
    let g = check_change(&world, f);
    assert!(world.despawn(world.key(entity).unwrap()));
    check_change(&world, g);
    world.restore_world_data(&baseline).unwrap();
    assert_eq!(world.state_hash(), b);
}

#[test]
fn custom_components_may_change_through_shared_references() {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use xgc_reflect::{ComponentId, FieldDescriptor, FieldType};

    #[derive(Clone, Default)]
    struct Shared(Arc<AtomicU32>);

    impl Component for Shared {
        // 即使外部实现选用了与内建列相同的 ID，也不能凭 ID 缓存。
        const ID: ComponentId = Velocity::ID;
        const NAME: &'static str = "test.shared";
        fn default_value() -> Self {
            Self::default()
        }
        fn fields() -> Vec<FieldDescriptor> {
            vec![FieldDescriptor::new("value", FieldType::U32, Value::I64(0))]
        }
        fn get_field(&self, _: &str) -> Option<Value> {
            Some(Value::I64(i64::from(self.0.load(Ordering::Relaxed))))
        }
    }
    let mut world = World::new();
    let key = world.spawn((Shared::default(),));
    let first = world.state_hash();
    world
        .get::<Shared>(key)
        .unwrap()
        .0
        .store(1, Ordering::Relaxed);
    assert_ne!(world.state_hash(), first);
}
