//! 用独立的测试声明走项目组件的真实世界入口，不复制示例插件的目录。

use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};

use xgc_base::EntityId;
use xgc_reflect::{Component, ComponentId, F32Component, F32Field, RegistryError, Value};
use xgc_world::{
    apply_prefab_overrides, builtin_registry, instantiate_prefab, instantiate_prefab_with_ids,
    plan_prefab_apply, revert_prefab, revert_prefab_with_ids, Command, ComponentData, EntityData,
    HostUiInput, Journal, Name, Parent, PrefabFieldOverride, ProjectComponents, World, WorldData,
};

const GAIN: ComponentId = ComponentId(0x8f00_0101);
const WAVE: ComponentId = ComponentId(0x8f00_0102);
const GAIN_ID: EntityId = EntityId::from_raw(2);
const WAVE_ID: EntityId = EntityId::from_raw(3);

fn definitions() -> [F32Component; 2] {
    [
        F32Component {
            id: GAIN,
            name: "fixture.gain".into(),
            summary: "信号增益".into(),
            fields: vec![F32Field {
                name: "level".into(),
                default: 0.0,
                range: Some((-24.0, 24.0)),
                step: Some(0.5),
                unit: Some("dB".into()),
                doc: "测试信号的增益".into(),
            }],
        },
        F32Component {
            id: WAVE,
            name: "fixture.wave".into(),
            summary: "采样参数".into(),
            fields: vec![
                F32Field {
                    name: "floor".into(),
                    default: 0.6,
                    range: Some((0.1, 5.0)),
                    step: Some(0.05),
                    unit: None,
                    doc: "输出下界".into(),
                },
                F32Field {
                    name: "hz".into(),
                    default: 0.5,
                    range: Some((0.0, 5.0)),
                    step: None,
                    unit: Some("Hz".into()),
                    doc: "每秒周期数".into(),
                },
            ],
        },
    ]
}

fn component_data(component: ComponentId) -> ComponentData {
    ComponentData {
        component,
        fields: Vec::new(),
    }
}

fn data_for(id: EntityId, component: ComponentId) -> EntityData {
    let mut data = EntityData::new(id);
    data.components.push(component_data(component));
    data
}

fn sample_data() -> WorldData {
    WorldData {
        revision: 10,
        next_id: 4,
        entities: vec![data_for(GAIN_ID, GAIN), data_for(WAVE_ID, WAVE)],
        ..WorldData::default()
    }
}

#[test]
fn schema_defaults_hash_and_replay_share_one_declaration() {
    let mut defs = definitions();
    defs[1].fields[0].default = 0.125;
    let catalog = ProjectComponents::new(defs.clone()).unwrap();
    let reversed = ProjectComponents::new(defs.into_iter().rev()).unwrap();
    let schema = catalog.registry().schema();
    assert_eq!(
        serde_json::to_vec(&schema).unwrap(),
        serde_json::to_vec(&reversed.registry().schema()).unwrap()
    );
    assert!(catalog.registry().validate().is_empty());
    let baseline = builtin_registry().schema();
    assert_eq!(&schema.types[..baseline.types.len()], &baseline.types);
    assert_eq!(catalog.registry().len(), baseline.types.len() + 2);
    let wave = catalog.registry().by_name("fixture.wave").unwrap();
    assert_eq!(wave.fields[0].name, "floor");
    assert_eq!(wave.fields[0].ty, "f32");
    assert_eq!(wave.fields[0].default, Value::F64(0.125));
    assert_eq!(wave.fields[1].name, "hz");
    assert_eq!(wave.fields[1].unit.as_deref(), Some("Hz"));

    let mut world = catalog.create_world();
    world.restore_world_data(&sample_data()).unwrap();
    assert_eq!(
        world.get_field(GAIN_ID, GAIN, "level"),
        Some(Value::F64(0.0))
    );
    assert_eq!(
        world.get_field(WAVE_ID, WAVE, "floor"),
        Some(wave.fields[0].default.clone())
    );
    assert_eq!(world.get_field(WAVE_ID, WAVE, "hz"), Some(Value::F64(0.5)));
    let baseline_hash = world.state_hash();
    let initial = world.snapshot();
    let plan = world.plan(vec![Command::SetField {
        entity: GAIN_ID,
        component: GAIN,
        field: "level".into(),
        value: Value::F64(-14.0),
    }]);
    assert!(plan.is_valid(), "{:?}", plan.diagnostics);
    let mut journal = Journal::new();
    world.apply_logged(&plan, &mut journal).unwrap();
    assert_eq!(
        world.get_field(GAIN_ID, GAIN, "level"),
        Some(Value::F64(-14.0))
    );
    assert_ne!(world.state_hash(), baseline_hash);

    let mut replay = reversed.create_world();
    assert_eq!(
        journal.replay(&mut replay, &initial).unwrap(),
        world.state_hash()
    );
    assert_eq!(replay.world_data(), world.world_data());
    let bytes = serde_json::to_vec(&world.world_data()).unwrap();
    replay
        .restore_world_data(&serde_json::from_slice(&bytes).unwrap())
        .unwrap();
    assert_eq!(serde_json::to_vec(&replay.world_data()).unwrap(), bytes);
    assert_eq!(replay.state_hash(), world.state_hash());
}

#[test]
fn add_set_and_revert_keep_entity_identity_and_use_stored_f32() {
    let catalog = ProjectComponents::new(definitions()).unwrap();
    let mut world = catalog.create_world();
    let original = world.spawn((Name {
        value: "原有实体".into(),
    },));
    let id = world.entity(original).unwrap();
    let hash = world.state_hash();
    let plan = world.plan(vec![
        Command::AddComponent {
            entity: id,
            component: component_data(WAVE),
        },
        Command::SetField {
            entity: id,
            component: WAVE,
            field: "floor".into(),
            value: Value::F64(0.1),
        },
    ]);
    assert!(plan.is_valid(), "{:?}", plan.diagnostics);
    let applied = world.apply(&plan).unwrap();
    assert_ne!(world.key(id), Some(original));
    assert_eq!(
        world.get_field(id, WAVE, "floor"),
        Some(Value::F64(f64::from(0.1_f32)))
    );
    assert_eq!(world.get_field(id, WAVE, "hz"), Some(Value::F64(0.5)));
    assert!(World::validate_data(&world.world_data(), catalog.registry()).is_empty());
    assert_eq!(
        world.get::<Name>(world.key(id).unwrap()).unwrap().value,
        "原有实体"
    );
    world.revert(&applied).unwrap();
    assert_eq!(world.state_hash(), hash);
    assert_eq!(world.get_field(id, WAVE, "floor"), None);
}

#[test]
fn invalid_f32_data_is_rejected_without_mutation_or_unload() {
    let catalog = ProjectComponents::new(definitions()).unwrap();
    let mut world = catalog.create_world();
    world.restore_world_data(&sample_data()).unwrap();
    let before = world.world_data();
    let key = world.key(WAVE_ID);
    let hash = world.state_hash();
    let mut incoming = sample_data();
    for value in [
        Value::F64(5.01),
        Value::F64(f64::NAN),
        Value::F64(f64::INFINITY),
        Value::F64(f64::MAX),
        Value::I64(1),
    ] {
        incoming.entities[1].components[0].fields = vec![("floor".into(), value.clone())];
        assert_eq!(World::validate_data(&incoming, catalog.registry()).len(), 1);
        let err = world
            .restore_world_data_with(&incoming, |_| panic!("坏数据不能卸载当前世界"))
            .unwrap_err();
        assert!(err.contains("fixture.wave.floor"), "{err}");
        assert!(world.set_field(WAVE_ID, WAVE, "floor", &value).is_err());
    }
    assert_eq!(world.world_data(), before);
    assert_eq!(world.key(WAVE_ID), key);
    assert_eq!(world.state_hash(), hash);
}

#[test]
fn prefab_clone_and_revert_keep_project_rows_and_persistent_identity() {
    let catalog = ProjectComponents::new(definitions()).unwrap();
    let mut world = catalog.create_world();
    let mut asset = sample_data();
    asset.entities[1].components[0].fields = vec![("hz".into(), Value::F64(1.0))];
    let first = instantiate_prefab(&mut world, &asset, Some("fixture.prefab.json")).unwrap();
    let second = instantiate_prefab(&mut world, &asset, Some("fixture.prefab.json")).unwrap();
    let id = second[1].1;
    world
        .set_field(id, WAVE, "floor", &Value::F64(2.0))
        .unwrap();
    assert!(world.despawn(world.key(first[1].1).unwrap()));
    // 删除第一行后，移动过来的第二行仍保有两列作者值。
    assert_eq!(world.get_field(id, WAVE, "floor"), Some(Value::F64(2.0)));
    assert_eq!(world.get_field(id, WAVE, "hz"), Some(Value::F64(1.0)));
    let old_key = world.key(id);
    let single = WorldData {
        entities: vec![asset.entities.remove(1)],
        ..asset
    };
    assert_eq!(
        revert_prefab(&mut world, &single, id).unwrap(),
        vec![(WAVE_ID, id)]
    );
    assert_ne!(world.key(id), old_key);
    assert_eq!(
        world.get_field(id, WAVE, "floor"),
        Some(Value::F64(f64::from(0.6_f32)))
    );
    assert_eq!(world.get_field(id, WAVE, "hz"), Some(Value::F64(1.0)));
}

#[test]
fn prefab_preflights_project_components_before_reserving_ids() {
    let catalog = ProjectComponents::new(definitions()).unwrap();
    let mut world = World::new();
    let existing = world.spawn((Name::default(),));
    let id = world.entity(existing).unwrap();
    let before = world.world_data();
    let reserved = Cell::new(false);
    let reserve = |start: EntityId, count: usize| {
        reserved.set(true);
        Ok(start.raw()..start.raw() + count as u64)
    };
    let asset = sample_data();
    let err = instantiate_prefab_with_ids(&mut world, &asset, None, reserve).unwrap_err();
    assert!(err.contains("组件未注册"), "{err}");
    assert!(!reserved.get(), "缺少注册不能提交永久 ID 的高水位");
    assert_eq!(world.world_data(), before);
    assert_eq!(world.key(id), Some(existing));

    let mut world = catalog.create_world();
    let original = WorldData {
        entities: vec![asset.entities[0].clone()],
        ..WorldData::default()
    };
    let instance =
        instantiate_prefab(&mut world, &original, Some("fixture.prefab.json")).unwrap()[0].1;
    let key = world.key(instance);
    let before = world.world_data();
    let mut invalid = asset;
    invalid.entities[1].components[0].fields = vec![("hz".into(), Value::F64(-1.0))];
    let err = revert_prefab_with_ids(&mut world, &invalid, instance, reserve).unwrap_err();
    assert!(err.contains("fixture.wave.hz"), "{err}");
    assert!(!reserved.get(), "Revert 不能给坏组件提前发号");
    assert_eq!(world.world_data(), before);
    assert_eq!(world.key(instance), key);
}

#[test]
fn variant_override_uses_registered_f32_factory_and_range() {
    let catalog = ProjectComponents::new(definitions()).unwrap();
    let base = WorldData {
        entities: vec![data_for(WAVE_ID, WAVE)],
        ..WorldData::default()
    };
    let mut edit = PrefabFieldOverride {
        source_id: WAVE_ID,
        component: WAVE,
        field_path: "floor".into(),
        value: Value::F64(0.1),
    };
    assert!(
        apply_prefab_overrides(&base, std::slice::from_ref(&edit), &builtin_registry()).is_err()
    );
    let projected =
        apply_prefab_overrides(&base, std::slice::from_ref(&edit), catalog.registry()).unwrap();
    assert!(base.entities[0].components[0].fields.is_empty());
    assert_eq!(
        projected.entities[0].components[0].fields,
        vec![("floor".into(), Value::F64(f64::from(0.1_f32)))]
    );
    edit.value = Value::F64(0.01);
    assert!(apply_prefab_overrides(&base, &[edit], catalog.registry()).is_err());
}

#[test]
fn structural_prefab_apply_reads_project_columns_in_saved_scene() {
    let catalog = ProjectComponents::new(definitions()).unwrap();
    let asset = WorldData {
        next_id: 4,
        entities: vec![data_for(GAIN_ID, GAIN)],
        ..WorldData::default()
    };
    let mut world = catalog.create_world();
    let root = instantiate_prefab(&mut world, &asset, Some("fixture.prefab.json")).unwrap()[0].1;
    let saved = world.world_data();
    let key = world.spawn((Parent { entity: root },));
    let child = world.entity(key).unwrap();
    let plan = world.plan(vec![Command::AddComponent {
        entity: child,
        component: component_data(WAVE),
    }]);
    world.apply(&plan).unwrap();
    let before = world.world_data();
    let plan = plan_prefab_apply(&world, &saved, &asset, root).unwrap();
    let allocated = plan.source_id_minimum().unwrap();
    let (projected, binding) = plan.finish(Some(allocated)).unwrap();
    let (local, binding) = binding.unwrap();
    assert_eq!(local, child);
    assert_eq!(binding.source_id, allocated.raw());
    assert_eq!(projected.entities.last().unwrap().id, allocated);
    assert!(projected
        .entities
        .last()
        .unwrap()
        .components
        .iter()
        .any(|data| data.component == WAVE));
    assert_eq!(world.world_data(), before);
}

#[test]
fn empty_project_snapshot_guards_future_journal_changes() {
    let catalog = ProjectComponents::new(definitions()).unwrap();
    let mut world = catalog.create_world();
    let initial = world.snapshot();
    let mut journal = Journal::new();
    let plan = world.plan(vec![Command::Spawn {
        data: data_for(GAIN_ID, GAIN),
    }]);
    world.apply_logged(&plan, &mut journal).unwrap();

    let mut wrong = definitions();
    wrong[0].fields[0].default = -0.0;
    let different = ProjectComponents::new(wrong).unwrap();
    for (mut target, expected) in [
        (World::new(), "缺少项目 schema"),
        (different.create_world(), "schema 不一致"),
    ] {
        let key = target.spawn((Name::default(),));
        let id = target.entity(key).unwrap();
        target.set_host_ui_input(HostUiInput::default());
        let before = target.world_data();
        let err = journal.replay(&mut target, &initial).unwrap_err();
        assert!(err.contains(expected), "{err}");
        assert_eq!(target.world_data(), before);
        assert_eq!(target.key(id), Some(key));
        assert!(target.host_ui_input().is_some());
    }
}

#[test]
fn entity_and_world_snapshots_preflight_columns() {
    let mut world = ProjectComponents::new(definitions())
        .unwrap()
        .create_world();
    world.restore_world_data(&sample_data()).unwrap();
    let snapshot = world.snapshot();
    let entity = world.capture_entity(WAVE_ID).unwrap();
    let mut wrong = definitions();
    wrong[1].fields.reverse();
    let mut conflicting = ProjectComponents::new(wrong).unwrap().create_world();
    let existing = conflicting.spawn((Name::default(),));
    let before = conflicting.world_data();
    assert!(conflicting
        .restore_entity(entity)
        .unwrap_err()
        .contains("schema 不一致"));
    assert!(conflicting
        .restore_snapshot(&snapshot)
        .unwrap_err()
        .contains("schema 不一致"));
    assert_eq!(conflicting.world_data(), before);
    assert_eq!(conflicting.entity(existing), Some(before.entities[0].id));

    let mut equivalent = ProjectComponents::new(definitions())
        .unwrap()
        .create_world();
    equivalent.set_host_ui_input(HostUiInput::default());
    equivalent.restore_snapshot(&snapshot).unwrap();
    assert_eq!(equivalent.world_data(), world.world_data());
    assert_eq!(equivalent.state_hash(), world.state_hash());
    assert!(equivalent.host_ui_input().is_none());
}

#[derive(Clone, Default, Component)]
#[component(id = 0x8f00_0101, name = "fixture.typed")]
struct TypedCollision {
    value: f32,
}

#[test]
fn typed_spawn_and_registration_cannot_replace_project_columns() {
    let mut world = ProjectComponents::new(definitions())
        .unwrap()
        .create_world();
    let before = world.world_data();
    assert!(catch_unwind(AssertUnwindSafe(
        || world.spawn((TypedCollision::default(),))
    ))
    .is_err());
    assert!(catch_unwind(AssertUnwindSafe(
        || world.register_component::<TypedCollision>()
    ))
    .is_err());
    assert_eq!(world.world_data(), before);
    world.restore_world_data(&sample_data()).unwrap();
    assert_eq!(
        world.get_field(GAIN_ID, GAIN, "level"),
        Some(Value::F64(0.0))
    );
    assert!(world
        .get::<TypedCollision>(world.key(GAIN_ID).unwrap())
        .is_none());

    let mut typed = World::new();
    let key = typed.spawn((TypedCollision::default(),));
    let typed = typed
        .capture_entity(typed.entity(key).unwrap())
        .unwrap()
        .with_id(EntityId::from_raw(7));
    let before = world.world_data();
    assert!(world
        .restore_entity(typed)
        .unwrap_err()
        .contains("schema 不一致"));
    assert_eq!(world.world_data(), before);
}

#[test]
fn zero_field_components_occupy_rows() {
    let mut defs = definitions();
    defs[0].fields.clear();
    let catalog = ProjectComponents::new(defs).unwrap();
    let mut world = catalog.create_world();
    world.restore_world_data(&sample_data()).unwrap();
    let copy = instantiate_prefab(&mut world, &sample_data(), None).unwrap()[0].1;
    assert!(world.despawn(world.key(GAIN_ID).unwrap()));
    let expected = world.world_data();
    assert!(expected
        .entities
        .iter()
        .find(|data| data.id == copy)
        .unwrap()
        .components[0]
        .fields
        .is_empty());
    let mut restored = catalog.create_world();
    restored.restore_snapshot(&world.snapshot()).unwrap();
    assert_eq!(restored.world_data(), expected);
}

#[test]
fn invalid_declarations_never_publish_a_catalog() {
    let mut bad = definitions();
    bad[1].id = GAIN;
    assert!(
        matches!(ProjectComponents::new(bad), Err(RegistryError::DuplicateId(id)) if id == GAIN.0)
    );
    let mut bad = definitions();
    bad[1].name = Name::NAME.into();
    assert!(matches!(
        ProjectComponents::new(bad),
        Err(RegistryError::DuplicateName(_))
    ));
    let mut bad = definitions();
    bad[1].id = Name::ID;
    assert!(
        matches!(ProjectComponents::new(bad), Err(RegistryError::DuplicateId(id)) if id == Name::ID.0)
    );
    let mut bad = definitions();
    bad[1].fields[1].name = "floor".into();
    assert!(matches!(
        ProjectComponents::new(bad),
        Err(RegistryError::InvalidDefinition(_))
    ));
    for (default, range, step) in [
        (f32::NAN, None, None),
        (0.5, Some((4.0, 1.0)), None),
        (0.5, Some((0.6, 1.0)), None),
        (0.5, None, Some(0.0)),
    ] {
        let mut bad = definitions();
        let field = &mut bad[1].fields[1];
        (field.default, field.range, field.step) = (default, range, step);
        assert!(matches!(
            ProjectComponents::new(bad),
            Err(RegistryError::InvalidDefinition(_))
        ));
    }
}

/// 缺口②：插件组件的注册键就是组件 ID（`F32Component.id`）。把实例成员从
/// `fixture.gain` 换成 `fixture.wave` 属于注册键变化；结构性 Apply 应保留成员
/// `source_id`，只把资产里的组件键与字段值换成实例当前值。
#[test]
#[ignore = "M3 缺口②：插件注册键（组件 ID）变化的结构性 Apply 仍开放"]
fn structural_apply_accepts_plugin_registration_key_change_on_member() {
    let catalog = ProjectComponents::new(definitions()).unwrap();
    let asset = WorldData {
        next_id: 4,
        entities: vec![data_for(GAIN_ID, GAIN)],
        ..WorldData::default()
    };
    let mut world = catalog.create_world();
    let root = instantiate_prefab(&mut world, &asset, Some("fixture.prefab.json")).unwrap()[0].1;
    let saved = world.world_data();
    let plan = world.plan(vec![
        Command::RemoveComponent {
            entity: root,
            component: GAIN,
        },
        Command::AddComponent {
            entity: root,
            component: component_data(WAVE),
        },
    ]);
    world.apply(&plan).unwrap();
    let plan = plan_prefab_apply(&world, &saved, &asset, root)
        .unwrap_or_else(|error| panic!("插件注册键变化应走结构性 Apply：{error}"));
    let (projected, binding) = plan.finish(None).unwrap();
    assert!(binding.is_none(), "注册键变化不应分配新的来源 ID");
    let member = projected
        .entities
        .iter()
        .find(|entity| entity.id == GAIN_ID)
        .expect("资产应保留成员来源 ID");
    assert!(
        member
            .components
            .iter()
            .any(|component| component.component == WAVE),
        "资产成员应换成 fixture.wave 组件键：{:?}",
        member.components
    );
    assert!(
        member
            .components
            .iter()
            .all(|component| component.component != GAIN),
        "资产成员不应保留旧注册键 fixture.gain：{:?}",
        member.components
    );
}
