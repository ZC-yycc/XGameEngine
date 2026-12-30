//! 字段事务按来源映射引用，拒绝不可寻址或有歧义的来源。

use std::collections::BTreeMap;

use xgc_base::EntityId;
use xgc_reflect::{Component, FieldPath, ReflectValue};
use xgc_world::{
    builtin_registry, instantiate_prefab, Animator, Command, Name, Parent, PrefabInstance, Value,
    World,
};

const SOURCE: &str = "Prefabs/fixture.prefab.json";
const KEY: &str = "a.\"b\\c]";

#[derive(Clone, Default, Component)]
#[component(id = 0xF001, name = "test.links")]
struct Links {
    routes: BTreeMap<String, Vec<Link>>,
}

#[derive(Clone, Debug, PartialEq, Eq, ReflectValue)]
struct Link {
    entity: EntityId,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            entity: EntityId::from_raw(0),
        }
    }
}

#[test]
fn field_revert_maps_nested_references_to_the_current_instance() {
    let mut prefab = World::new();
    let root = prefab.spawn((Links::default(),));
    let root_id = prefab.entity(root).unwrap();
    let child = prefab.spawn((Parent { entity: root_id },));
    let child_id = prefab.entity(child).unwrap();
    prefab.get_mut::<Links>(root).unwrap().routes.insert(
        KEY.into(),
        [child_id, root_id].map(|entity| Link { entity }).into(),
    );
    let data = prefab.world_data();

    let mut world = World::new();
    world.register_component::<Links>();
    let mut registry = builtin_registry();
    registry.register::<Links>().unwrap();
    world.spawn((Name::default(),));
    let collision = world.spawn((Name::default(),));
    assert_eq!(world.entity(collision), Some(child_id));
    let first = instantiate_prefab(&mut world, &data, Some(SOURCE)).unwrap();
    let second = instantiate_prefab(&mut world, &data, Some(SOURCE)).unwrap();
    let (root_id, child) = (first[0].1, first[1].1);
    let other_child = second[1].1;
    let root = world.key(root_id).unwrap();
    world.get_mut::<Links>(root).unwrap().routes.insert(
        KEY.into(),
        vec![
            Link {
                entity: other_child
            };
            2
        ],
    );
    let path = format!("routes{}[0].entity", FieldPath::key_segment(KEY));
    let before = world.world_data();
    let plan = world
        .plan_prefab_field_revert(&data, root_id, Links::ID, &path, &registry)
        .unwrap();
    assert_eq!(world.world_data(), before);
    assert!(matches!(
        plan.commands.as_slice(),
        [Command::SetField { entity, component, field, value: Value::Entity(id) }]
            if *entity == root_id && *component == Links::ID && field == &path && *id == child.raw()
    ));
    world.apply(&plan).unwrap();
    assert_eq!(
        world.get::<Links>(root).unwrap().routes[KEY],
        [child, other_child].map(|entity| Link { entity })
    );
    assert!(world
        .plan_prefab_field_revert(&data, root_id, Links::ID, &path, &registry)
        .unwrap()
        .is_empty());

    let plan = world
        .plan_prefab_field_revert(&data, root_id, Links::ID, "routes", &registry)
        .unwrap();
    world.apply(&plan).unwrap();
    assert_eq!(
        world.get::<Links>(root).unwrap().routes[KEY],
        [child, root_id].map(|entity| Link { entity })
    );
    assert!(world.despawn(world.key(child).unwrap()));
    let before = world.world_data();
    let error = world
        .plan_prefab_field_revert(&data, root_id, Links::ID, "routes", &registry)
        .unwrap_err();
    assert!(error.contains("当前实例中无法对位"), "{error}");
    assert_eq!(world.world_data(), before);
}

#[test]
fn field_revert_rejects_ambiguous_sources_and_invalid_paths_without_editing() {
    let mut prefab = World::new();
    let root = prefab.spawn((Animator::default(),));
    let root = prefab.entity(root).unwrap();
    prefab.spawn((Name::default(), Parent { entity: root }));
    let data = prefab.world_data();
    let mut world = World::new();
    let instance = instantiate_prefab(&mut world, &data, Some(SOURCE)).unwrap();
    let (root, child) = (instance[0].1, instance[1].1);
    let registry = builtin_registry();
    let before = world.world_data();
    for (entity, component, path) in [
        (root, Animator::ID, "blend_elapsed"),
        (root, Animator::ID, "events[0].time"),
        (root, Animator::ID, "events["),
        (root, Animator::ID, "missing"),
        (child, Animator::ID, "speed"),
        (child, Parent::ID, "entity"),
        (root, PrefabInstance::ID, "source_id"),
    ] {
        assert!(
            world
                .plan_prefab_field_revert(&data, entity, component, path, &registry)
                .is_err(),
            "{component}.{path}"
        );
    }
    let mut bad = data.clone();
    let child_source = bad.entities.pop().unwrap();
    let error = world
        .plan_prefab_field_revert(&bad, child, Name::ID, "value", &registry)
        .unwrap_err();
    assert!(error.contains("缺少来源实体"), "{error}");
    bad.entities.extend([child_source.clone(), child_source]);
    let error = world
        .plan_prefab_field_revert(&bad, child, Name::ID, "value", &registry)
        .unwrap_err();
    assert!(error.contains("来源实体 ID 重复"), "{error}");
    assert_eq!(world.world_data(), before);

    let mut duplicate = world
        .get::<PrefabInstance>(world.key(child).unwrap())
        .unwrap()
        .clone();
    duplicate.root = false;
    world.spawn((duplicate, Parent { entity: root }));
    let before = world.world_data();
    let error = world
        .plan_prefab_field_revert(&data, child, Name::ID, "value", &registry)
        .unwrap_err();
    assert!(error.contains("实例内的来源实体 ID 重复"), "{error}");
    assert_eq!(world.world_data(), before);
}

#[test]
fn scene_branch_captures_nested_links_and_rejects_deleted_external_zero() {
    let mut world = World::new();
    world.register_component::<Links>();
    let external = world.spawn((Name::default(),));
    let external_id = world.entity(external).unwrap();
    assert_eq!(external_id.raw(), 0);
    let root = world.spawn((Links::default(),));
    let root_id = world.entity(root).unwrap();
    let child = world.spawn((Parent { entity: root_id },));
    let child_id = world.entity(child).unwrap();
    world.get_mut::<Links>(root).unwrap().routes.insert(
        KEY.into(),
        [child_id, root_id, external_id]
            .map(|entity| Link { entity })
            .into(),
    );
    let branch = world
        .copy_branches(&[vec![root_id, child_id]], false)
        .unwrap();
    world.get_mut::<Links>(root).unwrap().routes.clear();
    let first = world.next_entity_id();
    let plan = world.plan_paste(&branch, first).unwrap();
    assert!(plan.is_valid());
    world.apply(&plan).unwrap();
    assert_eq!(
        world
            .get::<Links>(world.key(first).unwrap())
            .unwrap()
            .routes[KEY],
        [EntityId::from_raw(first.raw() + 1), first, external_id].map(|entity| Link { entity })
    );
    world.despawn(external);
    let before = world.world_data();
    assert!(world
        .plan_paste(&branch, world.next_entity_id())
        .unwrap_err()
        .contains("#0"));
    assert_eq!(world.world_data(), before);
}

#[test]
fn scene_branch_duplicate_remaps_cross_branch_links_and_keeps_external_entities() {
    let mut world = World::new();
    world.register_component::<Links>();
    let mut ids = Vec::new();
    for _ in 0..3 {
        let key = world.spawn((Links::default(),));
        ids.push(world.entity(key).unwrap());
    }
    let key = world.key(ids[1]).unwrap();
    world.get_mut::<Links>(key).unwrap().routes.insert(
        KEY.into(),
        ids.iter().copied().map(|entity| Link { entity }).collect(),
    );
    let copy = world
        .copy_branches(&[vec![ids[1]], vec![ids[2]]], true)
        .unwrap();
    let first = world.next_entity_id();
    let plan = world.plan_paste(&copy, first).unwrap();
    assert!(plan.is_valid());
    world.apply(&plan).unwrap();
    let roots = copy.pasted_roots(first);
    assert_eq!(
        world
            .get::<Links>(world.key(first).unwrap())
            .unwrap()
            .routes[KEY],
        [ids[0], roots[0], roots[1]].map(|entity| Link { entity })
    );
}

#[test]
fn scene_branch_rejects_broken_ancestors_and_cycles_before_copying() {
    let mut world = World::new();
    let parent = world.spawn((Parent {
        entity: EntityId::from_raw(999),
    },));
    let owner = world.entity(parent).unwrap();
    let child = world.spawn((Parent { entity: owner },));
    let selected = world.entity(child).unwrap();
    for broken in [EntityId::from_raw(999), selected] {
        world.get_mut::<Parent>(parent).unwrap().entity = broken;
        let before = world.world_data();
        for preserve in [true, false] {
            assert!(
                world.copy_branches(&[vec![selected]], preserve).is_err(),
                "{broken} {preserve}"
            );
        }
        assert_eq!(world.world_data(), before);
    }
}

#[test]
fn field_revert_restores_only_the_material_number_without_enabling_inheritance_overrides() {
    use xgc_world::Material;
    let mut prefab = World::new();
    prefab.spawn((Material {
        metallic: 0.25,
        roughness: 0.75,
        ..Default::default()
    },));
    let data = prefab.world_data();
    let mut world = World::new();
    let entity = instantiate_prefab(&mut world, &data, Some(SOURCE)).unwrap()[0].1;
    let key = world.key(entity).unwrap();
    let registry = builtin_registry();
    for (field, target) in [("metallic", 0.25), ("roughness", 0.75)] {
        for enabled in [false, true] {
            *world.get_mut::<Material>(key).unwrap() = Material {
                metallic: 0.5,
                roughness: 0.5,
                metallic_override: enabled,
                roughness_override: enabled,
                ..Default::default()
            };
            let plan = world
                .plan_prefab_field_revert(&data, entity, Material::ID, field, &registry)
                .unwrap();
            world.apply(&plan).unwrap();
            assert_eq!(
                world.get_field(entity, Material::ID, field),
                Some(Value::F64(target))
            );
            let material = world.get::<Material>(key).unwrap();
            assert_eq!(
                (material.metallic_override, material.roughness_override),
                (enabled, enabled),
                "{field}"
            );
            assert!(world
                .plan_prefab_field_revert(&data, entity, Material::ID, field, &registry)
                .unwrap()
                .is_empty());
        }
    }
}
