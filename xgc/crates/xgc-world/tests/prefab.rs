//! 预制体值写回和还原都按实例根与来源身份定位。

use std::f32::consts::FRAC_1_SQRT_2;

use xgc_base::EntityId;
use xgc_world::{
    instantiate_prefab, plan_prefab_apply, revert_prefab, Command, Component, ComponentData,
    GlobalTransform, Name, Parent, PrefabInstance, Script, Transform, Value, Velocity, World,
    WorldData,
};

const SOURCE: &str = "Prefabs/fixture.json";

fn test_asset() -> WorldData {
    let mut world = World::new();
    let root = world.spawn((
        Name {
            value: "root".into(),
        },
        Transform::default(),
    ));
    let root = world.entity(root).unwrap();
    world.spawn((
        Name {
            value: "child".into(),
        },
        Parent { entity: root },
    ));
    world.world_data()
}

fn attach(world: &mut World, entity: EntityId, parent: EntityId) {
    let plan = world.plan(vec![Command::AddComponent {
        entity,
        component: ComponentData {
            component: Parent::ID,
            fields: vec![("entity".into(), Value::Entity(parent.raw()))],
        },
    }]);
    world.apply(&plan).unwrap();
}

#[test]
fn apply_values_preserves_source_identity_and_asset_space() {
    let mut prefab = World::new();
    let placement = Transform {
        position: [4.0, 0.0, 0.0],
        ..Transform::default()
    };
    let asset_root = prefab.spawn((
        Name {
            value: "root".into(),
        },
        placement,
        GlobalTransform::from_local(&placement),
    ));
    let asset_root = prefab.entity(asset_root).unwrap();
    let hinge = Transform {
        position: [0.0, 2.0, 0.0],
        ..Transform::default()
    };
    let asset_hinge = prefab.spawn((
        hinge,
        GlobalTransform::default(),
        Parent { entity: asset_root },
    ));
    let asset_hinge = prefab.entity(asset_hinge).unwrap();
    let asset_child = prefab.spawn((
        Transform::default(),
        GlobalTransform::default(),
        Parent { entity: asset_root },
    ));
    let asset_child = prefab.entity(asset_child).unwrap();
    let mut asset = prefab.world_data();
    asset.next_id += 10;
    asset.entities.reverse();
    for entity in &mut asset.entities {
        entity.components.reverse();
    }

    let mut world = World::new();
    let outside = world.spawn((Transform::default(),));
    let outside = world.entity(outside).unwrap();
    let instance = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    let (_, root) = instance[0];
    let (_, hinge) = instance[1];
    let (_, child) = instance[2];
    attach(&mut world, root, outside);
    let root_key = world.key(root).unwrap();
    let child_key = world.key(child).unwrap();
    world.get_mut::<Name>(root_key).unwrap().value = "changed".into();
    world.get_mut::<Transform>(root_key).unwrap().position = [10.0, 20.0, 30.0];
    world.get_mut::<GlobalTransform>(root_key).unwrap().position = [100.0; 3];
    world.get_mut::<Parent>(child_key).unwrap().entity = hinge;
    world.get_mut::<Transform>(child_key).unwrap().position = [1.0, 3.0, 0.0];
    world
        .get_mut::<GlobalTransform>(child_key)
        .unwrap()
        .position = [200.0; 3];
    let before = world.world_data();

    let (applied, _) = plan_prefab_apply(&world, &before, &asset, child)
        .unwrap()
        .finish(None)
        .unwrap();

    assert_eq!(world.world_data(), before);
    assert_eq!(applied.revision, asset.revision);
    assert_eq!(applied.next_id, asset.next_id);
    for (asset, applied) in asset.entities.iter().zip(&applied.entities) {
        assert_eq!(applied.id, asset.id);
        assert_eq!(applied.revision, asset.revision);
        assert!(applied
            .components
            .iter()
            .map(|data| data.component)
            .eq(asset.components.iter().map(|data| data.component)));
    }
    prefab.restore_world_data(&applied).unwrap();
    let root_key = prefab.key(asset_root).unwrap();
    let child_key = prefab.key(asset_child).unwrap();
    assert_eq!(prefab.get::<Name>(root_key).unwrap().value, "changed");
    assert_eq!(prefab.get::<Transform>(root_key), Some(&placement));
    assert_eq!(
        prefab.get::<GlobalTransform>(root_key).unwrap().position,
        [4.0, 0.0, 0.0]
    );
    assert!(prefab.get::<Parent>(root_key).is_none());
    assert_eq!(prefab.get::<Parent>(child_key).unwrap().entity, asset_hinge);
    assert_eq!(
        prefab.get::<Transform>(child_key).unwrap().position,
        [1.0, 3.0, 0.0]
    );
    assert_eq!(
        prefab.get::<GlobalTransform>(child_key).unwrap().position,
        [5.0, 5.0, 0.0]
    );
}

#[test]
fn apply_rejects_bad_identity_and_preserves_script_order() {
    let mut prefab = World::new();
    let asset_root = prefab.spawn((
        Transform::default(),
        Script {
            paths: vec!["Scripts/initial.lua".into(), "Scripts/animate.lua".into()],
        },
        Name {
            value: "before".into(),
        },
    ));
    let asset_root = prefab.entity(asset_root).unwrap();
    let asset = prefab.world_data();
    let mut world = World::new();
    let instance = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    let root = instance[0].1;
    let root_key = world.key(root).unwrap();
    let mut duplicate = asset.clone();
    duplicate.entities.push(asset.entities[0].clone());
    let saved = world.world_data();
    assert!(plan_prefab_apply(&world, &saved, &duplicate, root).is_err());

    world.get_mut::<Name>(root_key).unwrap().value = "after".into();
    let (changed, _) = plan_prefab_apply(&world, &saved, &asset, root)
        .unwrap()
        .finish(None)
        .unwrap();
    prefab.restore_world_data(&changed).unwrap();
    assert_eq!(
        prefab
            .get::<Name>(prefab.key(asset_root).unwrap())
            .unwrap()
            .value,
        "after"
    );
    world.get_mut::<Script>(root_key).unwrap().paths.swap(0, 1);
    let (changed, _) = plan_prefab_apply(&world, &saved, &asset, root)
        .unwrap()
        .finish(None)
        .unwrap();
    prefab.restore_world_data(&changed).unwrap();
    assert_eq!(
        prefab
            .get::<Script>(prefab.key(asset_root).unwrap())
            .unwrap()
            .paths,
        ["Scripts/animate.lua", "Scripts/initial.lua"]
    );

    let extra = world.spawn((Parent { entity: root },));
    assert!(plan_prefab_apply(&world, &saved, &asset, root)
        .unwrap()
        .finish(None)
        .is_err());
    world.despawn(extra);
    let plan = world.plan(vec![Command::RemoveComponent {
        entity: root,
        component: Script::ID,
    }]);
    world.apply(&plan).unwrap();
    let (changed, _) = plan_prefab_apply(&world, &saved, &asset, root)
        .unwrap()
        .finish(None)
        .unwrap();
    assert!(changed.entities[0]
        .components
        .iter()
        .all(|c| c.component != Script::ID));
}

#[test]
fn revert_isolates_same_source_instances() {
    let mut asset = test_asset();
    let mut world = World::new();
    let outer_parent = world.spawn((Transform::default(),));
    let outer_parent = world.entity(outer_parent).unwrap();
    let first = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    let second = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    attach(&mut world, first[0].1, outer_parent);
    attach(&mut world, second[0].1, first[0].1);
    let other_root = world.entity_data(second[0].1).unwrap();
    let other_child = world.entity_data(second[1].1).unwrap();
    asset.entities.pop();

    let mapping = revert_prefab(&mut world, &asset, first[1].1).unwrap();

    assert_eq!(world.entity_data(second[0].1), Some(other_root));
    assert_eq!(world.entity_data(second[1].1), Some(other_child));
    assert_eq!(mapping, first[..1]);
    assert!(world.key(first[1].1).is_none());
    assert_eq!(
        world.get::<Parent>(world.key(first[0].1).unwrap()),
        Some(&Parent {
            entity: outer_parent
        })
    );

    let outer_root = world.entity_data(first[0].1).unwrap();
    let mapping = revert_prefab(&mut world, &asset, second[1].1).unwrap();
    assert_eq!(mapping, second[..1]);
    assert!(world.key(second[1].1).is_none());
    assert_eq!(world.entity_data(first[0].1), Some(outer_root));
    assert_eq!(
        world.get::<Parent>(world.key(second[0].1).unwrap()),
        Some(&Parent { entity: first[0].1 })
    );
}

#[test]
fn revert_parent_walk_stops_at_source_boundary() {
    let asset = test_asset();
    let mut world = World::new();
    let mapping = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    let child = world.key(mapping[1].1).unwrap();
    world.get_mut::<PrefabInstance>(child).unwrap().source = "different".into();
    let before = world.world_data();

    assert!(revert_prefab(&mut world, &asset, mapping[1].1).is_err());
    assert_eq!(world.world_data(), before);

    let current = revert_prefab(&mut world, &asset, mapping[0].1).unwrap();
    assert_ne!(current[1].1, mapping[1].1);
    assert_eq!(
        world.entity_data(mapping[1].1),
        Some(before.entities[1].clone())
    );
}

#[test]
fn revert_restores_child_poses_in_the_instance_parent_chain() {
    let mut prefab = World::new();
    let root = prefab.spawn((Transform::default(), GlobalTransform::default()));
    let root = prefab.entity(root).unwrap();
    let child_pose = Transform {
        position: [1.0, 2.0, 3.0],
        rotation: [0.0, FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2],
        scale: [4.0, 2.0, 1.0],
    };
    let child = prefab.spawn((
        child_pose,
        GlobalTransform::from_local(&child_pose),
        Parent { entity: root },
    ));
    let grandchild_pose = Transform {
        position: [1.0, 0.0, -2.0],
        ..Transform::default()
    };
    prefab.spawn((
        grandchild_pose,
        GlobalTransform::from_local(&grandchild_pose),
        Parent {
            entity: prefab.entity(child).unwrap(),
        },
    ));
    let mut asset = prefab.world_data();
    // 父链不能依赖文件中的实体顺序，层级更新前全局变换可能仍是局部值。
    asset.entities.reverse();

    let mut world = World::new();
    let ancestor_pose = Transform {
        position: [10.0, 0.0, 2.0],
        rotation: [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2],
        scale: [2.0, 3.0, 1.0],
    };
    let ancestor = world.spawn((ancestor_pose, GlobalTransform::from_local(&ancestor_pose)));
    let outer_pose = Transform {
        position: [2.0, 4.0, 0.0],
        ..Transform::default()
    };
    let outer = world.spawn((
        outer_pose,
        GlobalTransform::default(),
        Parent {
            entity: world.entity(ancestor).unwrap(),
        },
    ));
    let outer = world.entity(outer).unwrap();
    let first = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    let second = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    attach(&mut world, first[0].1, outer);
    attach(&mut world, second[0].1, outer);
    let other_entities: Vec<_> = second
        .iter()
        .map(|(_, id)| world.entity_data(*id).unwrap())
        .collect();

    let placement = Transform {
        position: [5.0, 2.0, -1.0],
        rotation: [FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2],
        scale: [3.0, 1.0, 2.0],
    };
    let root_key = world.key(first[0].1).unwrap();
    *world.get_mut::<Transform>(root_key).unwrap() = placement;
    let child_key = world.key(first[1].1).unwrap();
    *world.get_mut::<Transform>(child_key).unwrap() = Transform::default();
    *world.get_mut::<GlobalTransform>(child_key).unwrap() = GlobalTransform::default();

    let outer_global =
        GlobalTransform::compose(&GlobalTransform::from_local(&ancestor_pose), &outer_pose);
    let root_global = GlobalTransform::compose(&outer_global, &placement);
    let child_global = GlobalTransform::compose(&root_global, &child_pose);
    let grandchild_global = GlobalTransform::compose(&child_global, &grandchild_pose);

    // 从实例成员触发首次还原，然后从根重复操作。
    for selected in [first[1].1, first[0].1] {
        assert_eq!(revert_prefab(&mut world, &asset, selected).unwrap(), first);
        let root = world.key(first[0].1).unwrap();
        assert_eq!(world.get::<Parent>(root), Some(&Parent { entity: outer }));
        assert_eq!(world.get::<Transform>(root), Some(&placement));
        let child = world.key(first[1].1).unwrap();
        assert_eq!(world.get::<Transform>(child), Some(&child_pose));
        assert_eq!(world.get::<GlobalTransform>(root), Some(&root_global));
        assert_eq!(world.get::<GlobalTransform>(child), Some(&child_global));
        assert_eq!(
            world.get::<GlobalTransform>(world.key(first[2].1).unwrap()),
            Some(&grandchild_global)
        );
        for data in &other_entities {
            assert_eq!(world.entity_data(data.id).as_ref(), Some(data));
        }
    }
}

#[test]
fn revert_empty_asset_leaves_world_unchanged() {
    let mut world = World::new();
    let mapping = instantiate_prefab(&mut world, &test_asset(), Some(SOURCE)).unwrap();
    let before = world.world_data();

    let result = revert_prefab(&mut world, &WorldData::default(), mapping[0].1);

    assert_eq!(world.world_data(), before);
    assert!(result.is_err());
}

fn placement_pose() -> Transform {
    Transform {
        position: [5.0, 2.0, -1.0],
        rotation: [FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2],
        scale: [3.0, 1.0, 2.0],
    }
}

struct RevertSetup {
    asset: WorldData,
    world: World,
    members: Vec<(EntityId, EntityId)>,
    outer: EntityId,
    leaf_source: EntityId,
    first: EntityId,
    root_global: GlobalTransform,
    child_global: GlobalTransform,
    leaf_global: GlobalTransform,
}

/// 构造「实例已摆放、外部父链非平凡、子节点被改坏、资产新增一个叶成员」的现场。
/// 父链与资产顺序都刻意不按文件顺序排列，避免测试只对一种遍历顺序成立。
fn revert_setup() -> RevertSetup {
    let mut prefab = World::new();
    let asset_root = prefab.spawn((
        Name {
            value: "root".into(),
        },
        Transform::default(),
        GlobalTransform::default(),
    ));
    let asset_root = prefab.entity(asset_root).unwrap();
    let child_pose = Transform {
        position: [1.0, 2.0, 3.0],
        rotation: [0.0, FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2],
        scale: [4.0, 2.0, 1.0],
    };
    prefab.spawn((
        Name {
            value: "child".into(),
        },
        child_pose,
        GlobalTransform::from_local(&child_pose),
        Parent { entity: asset_root },
    ));
    let base_asset = prefab.world_data();

    let mut world = World::new();
    let ancestor_pose = Transform {
        position: [10.0, 0.0, 2.0],
        rotation: [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2],
        scale: [2.0, 3.0, 1.0],
    };
    let ancestor = world.spawn((ancestor_pose, GlobalTransform::from_local(&ancestor_pose)));
    let ancestor = world.entity(ancestor).unwrap();
    let outer_pose = Transform {
        position: [2.0, 4.0, 0.0],
        ..Transform::default()
    };
    let outer = world.spawn((
        outer_pose,
        GlobalTransform::default(),
        Parent { entity: ancestor },
    ));
    let outer = world.entity(outer).unwrap();
    let members = instantiate_prefab(&mut world, &base_asset, Some(SOURCE)).unwrap();
    attach(&mut world, members[0].1, outer);
    let placement = placement_pose();
    *world
        .get_mut::<Transform>(world.key(members[0].1).unwrap())
        .unwrap() = placement;
    let child_key = world.key(members[1].1).unwrap();
    *world.get_mut::<Transform>(child_key).unwrap() = Transform::default();
    *world.get_mut::<GlobalTransform>(child_key).unwrap() = GlobalTransform::default();

    let leaf_pose = Transform {
        position: [0.0, 3.0, 0.0],
        ..Transform::default()
    };
    let leaf_source = prefab.next_entity_id();
    prefab.spawn((
        Name {
            value: "leaf".into(),
        },
        leaf_pose,
        GlobalTransform::from_local(&leaf_pose),
        Parent { entity: asset_root },
    ));
    let mut asset = prefab.world_data();
    asset.entities.reverse();

    let outer_global =
        GlobalTransform::compose(&GlobalTransform::from_local(&ancestor_pose), &outer_pose);
    let root_global = GlobalTransform::compose(&outer_global, &placement);
    let child_global = GlobalTransform::compose(&root_global, &child_pose);
    let leaf_global = GlobalTransform::compose(&root_global, &leaf_pose);
    let first = world.next_entity_id();
    RevertSetup {
        asset,
        world,
        members,
        outer,
        leaf_source,
        first,
        root_global,
        child_global,
        leaf_global,
    }
}

#[test]
fn revert_plan_previews_without_side_effects_and_matches_direct_revert() {
    let planned = revert_setup();
    let mut planned_world = planned.world;
    let before = planned_world.world_data();
    let next_before = planned_world.next_entity_id();

    let (plan, mapping, root) = planned_world
        .plan_prefab_revert(&planned.asset, planned.members[1].1, planned.first)
        .unwrap();

    // 预览不得改世界、不得消耗 ID、不得留下事务。
    assert!(plan.is_valid(), "{:?}", plan.diagnostics);
    assert_eq!(planned_world.world_data(), before);
    assert_eq!(planned_world.next_entity_id(), next_before);
    assert_eq!(root, planned.members[0].1);
    assert_eq!(mapping.len(), 3);
    assert_eq!(mapping[0], planned.members[0]);
    assert_eq!(mapping[1], planned.members[1]);
    assert_eq!(mapping[2], (planned.leaf_source, planned.first));
    let spawns: Vec<_> = plan
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Spawn { data } => Some(data.id),
            _ => None,
        })
        .collect();
    assert_eq!(spawns, vec![planned.first], "只给新增成员领号");

    planned_world.apply(&plan).unwrap();
    let root_key = planned_world.key(planned.members[0].1).unwrap();
    let child_key = planned_world.key(planned.members[1].1).unwrap();
    let leaf_key = planned_world.key(planned.first).unwrap();
    assert_eq!(
        planned_world.get::<Parent>(root_key),
        Some(&Parent {
            entity: planned.outer
        })
    );
    assert_eq!(
        planned_world.get::<Transform>(root_key),
        Some(&placement_pose())
    );
    assert_eq!(
        planned_world.get::<Transform>(child_key),
        Some(&Transform {
            position: [1.0, 2.0, 3.0],
            rotation: [0.0, FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2],
            scale: [4.0, 2.0, 1.0],
        })
    );
    assert_eq!(
        planned_world.get::<PrefabInstance>(leaf_key),
        Some(&PrefabInstance {
            source: SOURCE.into(),
            source_id: planned.leaf_source.raw(),
            root: false,
        })
    );
    assert_eq!(
        planned_world.get::<Parent>(leaf_key),
        Some(&Parent {
            entity: planned.members[0].1
        })
    );
    assert_eq!(
        planned_world.get::<GlobalTransform>(root_key),
        Some(&planned.root_global)
    );
    assert_eq!(
        planned_world.get::<GlobalTransform>(child_key),
        Some(&planned.child_global)
    );
    assert_eq!(
        planned_world.get::<GlobalTransform>(leaf_key),
        Some(&planned.leaf_global)
    );

    // 与原有一次性还原逐字节同结果：只读计划只是把同一内核分成了预览与提交两段。
    let direct = revert_setup();
    let mut direct_world = direct.world;
    let direct_mapping =
        revert_prefab(&mut direct_world, &direct.asset, direct.members[1].1).unwrap();
    assert_eq!(direct_mapping, mapping);
    assert_eq!(direct_world.world_data(), planned_world.world_data());
}

#[test]
fn revert_plan_rejects_empty_asset_and_outsiders_without_side_effects() {
    let setup = revert_setup();
    let world = setup.world;
    let before = world.world_data();
    let next = world.next_entity_id();

    assert!(world
        .plan_prefab_revert(&WorldData::default(), setup.members[0].1, next)
        .is_err());
    assert!(world
        .plan_prefab_revert(&setup.asset, setup.outer, next)
        .is_err());
    assert_eq!(world.world_data(), before);
    assert_eq!(world.next_entity_id(), next);
}

/// 成员的新组件由结构性 Apply 写回资产，原有来源 ID 继续有效。
#[test]
fn structural_apply_accepts_component_addition_on_member() {
    let mut prefab = World::new();
    let root = prefab.spawn((
        Name {
            value: "root".into(),
        },
        Transform::default(),
    ));
    let root = prefab.entity(root).unwrap();
    prefab.spawn((
        Name {
            value: "child".into(),
        },
        Parent { entity: root },
    ));
    let asset = prefab.world_data();
    let mut world = World::new();
    let instance = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    let (_, child) = instance[1];
    let saved = world.world_data();
    let added = world.plan(vec![Command::AddComponent {
        entity: child,
        component: ComponentData::from_component(&Velocity::default()),
    }]);
    world.apply(&added).unwrap();
    let plan = plan_prefab_apply(&world, &saved, &asset, child)
        .unwrap_or_else(|error| panic!("成员组件新增应走结构性 Apply：{error}"));
    let (projected, binding) = plan.finish(None).unwrap();
    assert!(binding.is_none(), "组件变化不应分配新的来源 ID");
    let member = projected
        .entities
        .iter()
        .find(|entity| entity.id == asset.entities[1].id)
        .expect("资产应保留成员来源 ID");
    assert!(
        member
            .components
            .iter()
            .any(|component| component.component == Velocity::ID),
        "资产成员应新增 Velocity 组件：{:?}",
        member.components
    );
}

/// 删除组件不应删除或重建它所属的来源实体。
#[test]
fn structural_apply_accepts_component_removal_on_member() {
    let mut prefab = World::new();
    let root = prefab.spawn((
        Name {
            value: "root".into(),
        },
        Transform::default(),
    ));
    let root = prefab.entity(root).unwrap();
    prefab.spawn((
        Name {
            value: "child".into(),
        },
        Parent { entity: root },
        Velocity::default(),
    ));
    let asset = prefab.world_data();
    let mut world = World::new();
    let instance = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    let (_, child) = instance[1];
    let saved = world.world_data();
    let removed = world.plan(vec![Command::RemoveComponent {
        entity: child,
        component: Velocity::ID,
    }]);
    world.apply(&removed).unwrap();
    let plan = plan_prefab_apply(&world, &saved, &asset, child)
        .unwrap_or_else(|error| panic!("成员组件删除应走结构性 Apply：{error}"));
    let (projected, _) = plan.finish(None).unwrap();
    let member = projected
        .entities
        .iter()
        .find(|entity| entity.id == asset.entities[1].id)
        .expect("资产应保留成员来源 ID");
    assert!(
        member
            .components
            .iter()
            .all(|component| component.component != Velocity::ID),
        "资产成员应删除 Velocity 组件：{:?}",
        member.components
    );
}

/// 脚本路径的关联键变化与组件增删使用同一结构性 Apply，保留实例 ID。
#[test]
fn structural_apply_accepts_script_path_change_on_member() {
    let mut prefab = World::new();
    let root = prefab.spawn((
        Name {
            value: "root".into(),
        },
        Transform::default(),
        Script {
            paths: vec!["Scripts/a.lua".into()],
        },
    ));
    let root = prefab.entity(root).unwrap();
    prefab.spawn((
        Name {
            value: "child".into(),
        },
        Parent { entity: root },
    ));
    let asset = prefab.world_data();
    let mut world = World::new();
    let instance = instantiate_prefab(&mut world, &asset, Some(SOURCE)).unwrap();
    let (_, scripted) = instance[0];
    let saved = world.world_data();
    let key = world.key(scripted).unwrap();
    world.get_mut::<Script>(key).unwrap().paths =
        vec!["Scripts/a.lua".into(), "Scripts/b.lua".into()];
    let plan = plan_prefab_apply(&world, &saved, &asset, scripted)
        .unwrap_or_else(|error| panic!("脚本路径变化应走结构性 Apply：{error}"));
    let (projected, _) = plan.finish(None).unwrap();
    let root_member = projected
        .entities
        .iter()
        .find(|entity| entity.id == asset.entities[0].id)
        .expect("资产应保留根来源 ID");
    let script = root_member
        .components
        .iter()
        .find(|component| component.component == Script::ID)
        .expect("资产根应保留 Script 组件");
    assert_eq!(
        script.fields,
        vec![(
            "paths".into(),
            Value::List(vec![
                Value::String("Scripts/a.lua".into()),
                Value::String("Scripts/b.lua".into())
            ])
        )],
        "资产根的脚本路径应更新为实例里的新路径"
    );
}
