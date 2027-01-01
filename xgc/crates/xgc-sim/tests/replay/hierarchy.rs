use xgc_base::EntityId;
use xgc_sim::{HierarchySystem, System};
use xgc_world::{Component, GlobalTransform, Parent, Transform, Value, World};

#[test]
fn hierarchy_system_leaves_cycles_alone() {
    let mut world = World::new();
    let unchanged = GlobalTransform {
        position: [99.0, 3.0, 6.0],
        ..GlobalTransform::default()
    };
    let first_key = world.spawn((Transform::default(), Parent::default(), unchanged));
    let first = world.entity(first_key).unwrap();
    let second_key = world.spawn((Transform::default(), Parent { entity: first }, unchanged));
    let second = world.entity(second_key).unwrap();
    world.get_mut::<Parent>(first_key).unwrap().entity = second;
    let dependent = world.spawn((Transform::default(), Parent { entity: second }, unchanged));
    let root = world.spawn((Transform::default(), unchanged));
    let root_id = world.entity(root).unwrap();

    let mut hierarchy = HierarchySystem::default();
    let before = world.revision();
    let cycle_keys = [first_key, second_key, dependent];
    let cycle_revisions = cycle_keys.map(|key| {
        let id = world.entity(key).unwrap();
        world.entity_revision(id).unwrap()
    });
    hierarchy.run(&mut world, 0.0);
    assert_eq!(world.revision(), before + 3);
    assert_eq!(
        world.get::<GlobalTransform>(root),
        Some(&GlobalTransform::default())
    );
    for (key, revision) in cycle_keys.into_iter().zip(cycle_revisions) {
        assert_eq!(world.get::<GlobalTransform>(key), Some(&unchanged));
        assert_eq!(
            world.entity_revision(world.entity(key).unwrap()),
            Some(revision)
        );
    }

    // 类型化写 Parent 不推进 revision，仍要在下一次传播解开整条分支。
    world.get_mut::<Parent>(first_key).unwrap().entity = root_id;
    assert_eq!(world.revision(), before + 3);
    hierarchy.run(&mut world, 0.0);
    assert_eq!(world.revision(), before + 15);
    for key in cycle_keys {
        assert_eq!(
            world.get::<GlobalTransform>(key),
            Some(&GlobalTransform::default())
        );
    }
}

#[test]
fn hierarchy_resolves_parent_changes_and_reused_slots() {
    let mut world = World::new();
    let missing = EntityId::from_raw(42);
    let child = world.spawn((
        Transform {
            position: [1.0, 0.0, 0.0],
            ..Transform::default()
        },
        Parent { entity: missing },
        GlobalTransform::default(),
    ));
    let parent_local = Transform {
        position: [10.0, 0.0, 0.0],
        ..Transform::default()
    };
    let parent = world.spawn((parent_local, GlobalTransform::default()));
    let parent_id = world.entity(parent).unwrap();
    let only_local = world.spawn((parent_local,));
    let only_global = world.spawn((GlobalTransform::from_local(&parent_local),));
    let mut hierarchy = HierarchySystem::default();

    // 缺父、父不参与传播、父缺本地变换都应让子实体得到相同的位置。
    for alternate in [
        missing,
        world.entity(only_local).unwrap(),
        world.entity(only_global).unwrap(),
    ] {
        world.get_mut::<Parent>(child).unwrap().entity = alternate;
        hierarchy.run(&mut world, 0.0);
        assert_eq!(
            world.get::<GlobalTransform>(child).unwrap().position[0],
            1.0
        );
    }
    assert_eq!(
        world.get::<GlobalTransform>(only_global),
        Some(&GlobalTransform::default())
    );

    world.get_mut::<Parent>(child).unwrap().entity = parent_id;
    hierarchy.run(&mut world, 0.0);
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position[0],
        11.0
    );
    assert!(world.despawn(parent));
    let replacement = world.spawn((parent_local, GlobalTransform::default()));
    assert_eq!(replacement.index(), parent.index());
    assert_ne!(replacement.generation(), parent.generation());
    hierarchy.run(&mut world, 0.0);
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position[0],
        1.0
    );
    assert_eq!(
        world.get::<GlobalTransform>(replacement).unwrap().position[0],
        10.0
    );
}

#[test]
fn hierarchy_writeback_preserves_reflected_float_bits() {
    let local = std::hint::black_box(Transform {
        position: [-0.0, f32::from_bits(0x7f81_0011), f32::INFINITY],
        rotation: [1.0, -0.0, 0.0, 0.0],
        scale: [1.0, f32::NEG_INFINITY, 0.25],
    });
    let mut world = World::new();
    let key = world.spawn((local, GlobalTransform::default()));
    let reference = world.spawn((GlobalTransform::default(),));
    let reference_id = world.entity(reference).unwrap();
    HierarchySystem::default().run(&mut world, 0.0);

    // 与实际的反射入口比较位模式，覆盖普通相等比较看不见的 -0 和 NaN。
    for (field, value) in [
        ("position", Value::Vec3(local.position.map(f64::from))),
        ("rotation", Value::Quat(local.rotation.map(f64::from))),
        ("scale", Value::Vec3(local.scale.map(f64::from))),
    ] {
        world
            .set_field(reference_id, GlobalTransform::ID, field, &value)
            .unwrap();
    }
    let actual = world.get::<GlobalTransform>(key).unwrap();
    let expected = world.get::<GlobalTransform>(reference).unwrap();
    assert_eq!(
        actual.position.map(f32::to_bits),
        expected.position.map(f32::to_bits)
    );
    assert_eq!(
        actual.rotation.map(f32::to_bits),
        expected.rotation.map(f32::to_bits)
    );
    assert_eq!(
        actual.scale.map(f32::to_bits),
        expected.scale.map(f32::to_bits)
    );
}

#[test]
fn hierarchy_refreshes_sparse_local_and_reflected_edits() {
    let mut world = World::new();
    let root = world.spawn((
        Transform {
            position: [1.0, 0.0, 0.0],
            ..Transform::default()
        },
        GlobalTransform::default(),
    ));
    let root_id = world.entity(root).unwrap();
    let child = world.spawn((
        Transform {
            position: [2.0, 0.0, 0.0],
            ..Transform::default()
        },
        Parent { entity: root_id },
        GlobalTransform::default(),
    ));
    let mut hierarchy = HierarchySystem::default();
    hierarchy.run(&mut world, 0.0);
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position,
        [3.0, 0.0, 0.0]
    );

    // 类型化 get_mut 只登记单个实体，层级系统必须在稀疏路径里读到新位置。
    world.get_mut::<Transform>(root).unwrap().position[0] = 5.0;
    hierarchy.run(&mut world, 0.0);
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position,
        [7.0, 0.0, 0.0]
    );

    // 反射字段写入同样只登记单个实体，位置与旋转都要刷新。
    world
        .set_field(
            root_id,
            Transform::ID,
            "position",
            &Value::Vec3([2.0, 0.0, 0.0]),
        )
        .unwrap();
    world
        .set_field(
            root_id,
            Transform::ID,
            "rotation",
            &Value::Quat([0.0, 0.0, 1.0, 0.0]),
        )
        .unwrap();
    hierarchy.run(&mut world, 0.0);
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position,
        [0.0, 0.0, 0.0]
    );
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().rotation,
        [0.0, 0.0, 1.0, 0.0]
    );
    hierarchy.run(&mut world, 0.0);
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position,
        [0.0, 0.0, 0.0]
    );

    // 整列遍历走全量重读标记，父节点旋转变化必须传播到子节点。
    world.for_each_mut::<Transform>(|key, transform| {
        if key == root {
            transform.rotation = [0.0, 0.0, 0.0, 1.0];
        }
    });
    hierarchy.run(&mut world, 0.0);
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().rotation,
        [0.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position,
        [4.0, 0.0, 0.0]
    );

    // 并行写视图还原 Transform / Parent 后不能继续复用旧缓存或旧拓扑。
    let mut writes = world.extract_writes(&[Transform::ID]);
    writes.for_each_mut::<Transform>(|key, transform| {
        if key == root {
            transform.position[0] = 8.0;
        }
    });
    world.restore_writes(writes);
    hierarchy.run(&mut world, 0.0);
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position,
        [10.0, 0.0, 0.0]
    );
    world.for_each_mut::<Parent>(|key, parent| {
        if key == child {
            parent.entity = root_id;
        }
    });
    let other = world.spawn((Transform::default(), GlobalTransform::default()));
    let other_id = world.entity(other).unwrap();
    world
        .set_field(
            child_id(&world, child),
            Parent::ID,
            "entity",
            &Value::Entity(other_id.raw()),
        )
        .unwrap();
    hierarchy.run(&mut world, 0.0);
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position,
        [2.0, 0.0, 0.0]
    );
}

#[test]
fn scene_refresh_uses_resolved_parents_without_touching_revisions() {
    let mut world = World::new();
    let saved = GlobalTransform {
        position: [-39.0, -49.0, 0.0],
        scale: [2.0, 3.0, 4.0],
        ..Default::default()
    };
    let local = Transform {
        position: [4.0, 1.0, 2.0],
        ..Default::default()
    };
    let folder = world.spawn((xgc_world::Name::default(),));
    let group = Parent {
        entity: world.entity(folder).unwrap(),
    };
    let standalone = world.spawn((saved,));
    let grouped = world.spawn((group, saved));
    let placed = world.spawn((group, local, saved));
    let child = world.spawn((
        Parent {
            entity: world.entity(placed).unwrap(),
        },
        saved,
    ));
    // 无局部变换但有派生子项的节点仍是求解起点。
    let branch = world.spawn((group, saved));
    let leaf = world.spawn((
        Parent {
            entity: world.entity(branch).unwrap(),
        },
        local,
        saved,
    ));
    let keys = [folder, standalone, grouped, placed, child, branch, leaf];
    let revisions =
        |world: &World| keys.map(|key| world.entity_revision(world.entity(key).unwrap()).unwrap());
    let before = (world.revision(), revisions(&world));
    HierarchySystem::refresh_scene_globals(&mut world);
    assert_eq!((world.revision(), revisions(&world)), before);
    for key in [standalone, grouped] {
        assert_eq!(world.get::<GlobalTransform>(key), Some(&saved));
    }
    let origin = GlobalTransform::default();
    assert_eq!(world.get::<GlobalTransform>(branch), Some(&origin));
    let derived = GlobalTransform::compose(&origin, &local);
    for key in [placed, child, leaf] {
        assert_eq!(world.get::<GlobalTransform>(key), Some(&derived));
    }

    // 固定步仍写回整棵树，历史快照按原值恢复。
    let snapshot = world.world_data();
    HierarchySystem::default().run(&mut world, 1.0 / 60.0);
    assert_eq!(world.get::<GlobalTransform>(grouped), Some(&origin));
    world.restore_world_data(&snapshot).unwrap();
    assert_eq!(world.world_data(), snapshot);
}

fn child_id(world: &World, key: xgc_base::EntityKey) -> EntityId {
    world.entity(key).unwrap()
}
