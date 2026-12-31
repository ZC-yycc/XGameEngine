//! 挂载身份按成功的结构事务计算，不随运行句柄或值快照复制。

use std::cell::Cell;

use xgc_base::EntityId;
use xgc_reflect::{Component, ComponentId, F32Component, F32Field, Value};
use xgc_world::{
    instantiate_prefab, revert_prefab, AttachmentStamp, Command, ComponentData, EntityData,
    Journal, Name, Parent, Plan, ProjectComponents, World, WorldData,
};

const A: ComponentId = ComponentId(0x8f00_3101);
const B: ComponentId = ComponentId(0x8f00_3102);
const FIRST: EntityId = EntityId::from_raw(6);
const SECOND: EntityId = EntityId::from_raw(9);

fn catalog(default: f32) -> ProjectComponents {
    ProjectComponents::new(
        [(A, "fixture.stamp_a"), (B, "fixture.stamp_b")].map(|(id, name)| F32Component {
            id,
            name: name.into(),
            summary: String::new(),
            fields: vec![F32Field {
                name: "value".into(),
                default,
                range: Some((0.0, 1.0)),
                step: None,
                unit: None,
                doc: String::new(),
            }],
        }),
    )
    .unwrap()
}

fn component(component: ComponentId) -> ComponentData {
    ComponentData {
        component,
        fields: Vec::new(),
    }
}

fn entity(id: EntityId, ids: &[ComponentId]) -> EntityData {
    EntityData {
        components: ids.iter().copied().map(component).collect(),
        ..EntityData::new(id)
    }
}

fn loaded_world(default: f32) -> World {
    let mut world = catalog(default).create_world();
    world
        .restore_world_data(&WorldData {
            revision: 3,
            next_id: 10,
            // 两个实体同 archetype，删除早先一行时会交换最后一行。
            entities: vec![entity(SECOND, &[B, A]), entity(FIRST, &[A, B])],
            ..WorldData::default()
        })
        .unwrap();
    world
}

fn stamp(world: &World, entity: EntityId, component: ComponentId) -> AttachmentStamp {
    world.f32_attachment_stamp(entity, component).unwrap()
}

fn live(world: &World) -> Vec<(EntityId, ComponentId, AttachmentStamp)> {
    world.f32_attachments().collect()
}

fn set_field(entity: EntityId, component: ComponentId, value: f64) -> Command {
    Command::SetField {
        entity,
        component,
        field: "value".into(),
        value: Value::F64(value),
    }
}

fn reattach() -> Vec<Command> {
    vec![
        Command::RemoveComponent {
            entity: FIRST,
            component: A,
        },
        Command::AddComponent {
            entity: FIRST,
            component: component(A),
        },
    ]
}

#[test]
fn streamed_columns_keep_row_order_and_validate_all_schemas_before_unload() {
    let origin = xgc_world::WorldCell::ZERO;
    let mut world = loaded_world(0.0);
    let mut data = world.world_data();
    for row in &mut data.entities {
        let value = if row.id == FIRST { 0.25 } else { 0.75 };
        row.components
            .iter_mut()
            .find(|c| c.component == A)
            .unwrap()
            .fields = vec![("value".into(), Value::F64(value))];
        row.id = EntityId::from_raw(row.id.raw() + 10);
    }
    let before = live(&world);
    let foreign = loaded_world(1.0);
    let wrong = foreign.prepare_cell(origin, data.clone()).unwrap();
    let remove = [(FIRST, world.key(FIRST).unwrap())];
    assert!(world.exchange_cells(origin, &remove, vec![wrong]).is_err());
    assert_eq!(live(&world), before);
    let cell = world.prepare_cell(origin, data.clone()).unwrap();
    world.exchange_cells(origin, &remove, vec![cell]).unwrap();
    assert_eq!(live(&world).len(), 6);
    assert_eq!(stamp(&world, SECOND, A), before[2].2);
    assert_eq!(
        world.get_field(EntityId::from_raw(16), A, "value"),
        Some(Value::F64(0.25))
    );
    assert_eq!(
        world.get_field(EntityId::from_raw(19), A, "value"),
        Some(Value::F64(0.75))
    );
    let old = stamp(&world, EntityId::from_raw(16), A);
    let remove = data
        .entities
        .iter()
        .map(|r| (r.id, world.key(r.id).unwrap()))
        .collect::<Vec<_>>();
    world.exchange_cells(origin, &remove, vec![]).unwrap();
    assert_eq!(live(&world).len(), 2);
    let cell = world.prepare_cell(origin, data).unwrap();
    world.exchange_cells(origin, &[], vec![cell]).unwrap();
    assert_ne!(stamp(&world, EntityId::from_raw(16), A), old);
}

#[test]
fn successful_remove_then_add_gets_a_fresh_stamp_once_committed() {
    let mut world = loaded_world(0.0);
    let before = live(&world);
    let hash = world.state_hash();
    let plan = world.plan(reattach());
    assert!(plan.is_valid());
    assert_eq!(live(&world), before);
    let applied = world.apply(&plan).unwrap();
    let after = live(&world);
    assert_ne!(after[0].2, before[0].2, "同计划内重新附着也必须换代");
    assert_eq!(after[1..], before[1..]);
    assert_eq!(world.state_hash(), hash, "挂载标记不进入状态哈希");

    world.revert(&applied).unwrap();
    let reverted = live(&world);
    assert_ne!(reverted[0].2, after[0].2, "成功撤销也是一笔结构事务");
    assert_ne!(reverted[0].2, before[0].2);
    assert_eq!(reverted[1..], before[1..]);
    assert_eq!(world.state_hash(), hash);
}

#[test]
fn failed_plan_keeps_live_stamps_even_when_rows_were_rebuilt() {
    let mut world = loaded_world(0.0);
    let before = world.world_data();
    let old_key = world.key(FIRST);
    let before_stamps = live(&world);
    let mut commands = reattach();
    commands.push(set_field(FIRST, A, 2.0));
    // 公开计划可以绕过只读校验，迫使执行走中途失败和逆命令回滚。
    let plan = Plan {
        base_revision: world.revision(),
        commands,
        diagnostics: Vec::new(),
    };
    assert!(world.apply(&plan).is_err());
    assert_ne!(world.key(FIRST), old_key, "用例必须实际执行过结构命令");
    assert_eq!(world.world_data(), before);
    assert_eq!(live(&world), before_stamps);
}

#[test]
fn field_and_archetype_changes_preserve_live_order_and_identity() {
    let mut world = loaded_world(0.0);
    let before = live(&world);
    assert_eq!(
        before
            .iter()
            .map(|&(id, ty, _)| (id, ty))
            .collect::<Vec<_>>(),
        vec![(FIRST, A), (FIRST, B), (SECOND, A), (SECOND, B)]
    );
    let old_key = world.key(FIRST).unwrap();
    let plan = world.plan(vec![
        set_field(FIRST, A, 0.75),
        Command::AddComponent {
            entity: FIRST,
            component: ComponentData::from_component(&Name::default()),
        },
    ]);
    world.apply(&plan).unwrap();
    assert!(!world.is_alive(old_key));
    assert_eq!(world.get_field(FIRST, A, "value"), Some(Value::F64(0.75)));
    assert_eq!(live(&world), before);
    assert_eq!(world.f32_attachment_stamp(FIRST, Name::ID), None);
    assert_eq!(World::new().f32_attachments().count(), 0);
}

#[test]
fn replace_and_entity_history_keep_only_the_component_intersection() {
    let mut world = loaded_world(0.0);
    let initial = world.entity_data(FIRST).unwrap();
    let revision = world.revision();
    let kept = stamp(&world, FIRST, A);
    let removed = stamp(&world, FIRST, B);
    let old_key = world.key(FIRST);
    let mut data = entity(FIRST, &[A]);
    data.components[0].fields = vec![("value".into(), Value::F64(0.25))];
    let plan = world.plan(vec![Command::Replace { data }]);
    world.apply(&plan).unwrap();
    assert_ne!(world.key(FIRST), old_key);
    assert_eq!(world.f32_attachment_stamp(FIRST, A), Some(kept));
    assert_eq!(world.f32_attachment_stamp(FIRST, B), None);
    let replaced = world.entity_data(FIRST).unwrap();

    let mut bad = initial.clone();
    bad.components[0].fields = vec![("absent".into(), Value::F64(0.0))];
    let before_error = (world.world_data(), live(&world));
    assert!(world.restore_entity_history(&bad, revision).is_err());
    assert_eq!((world.world_data(), live(&world)), before_error);

    let redo = world.restore_entity_history(&initial, revision).unwrap();
    assert_eq!(redo, replaced);
    assert_eq!(world.revision(), revision);
    assert_eq!(stamp(&world, FIRST, A), kept);
    assert_ne!(stamp(&world, FIRST, B), removed);
    world.restore_entity_history(&redo, revision + 1).unwrap();
    assert_eq!(stamp(&world, FIRST, A), kept);
    assert_eq!(world.f32_attachment_stamp(FIRST, B), None);
}

#[test]
fn public_despawn_and_entity_restore_create_a_new_attachment() {
    let mut world = loaded_world(0.0);
    let entity = world.capture_entity(SECOND).unwrap();
    let old = stamp(&world, SECOND, A);
    let moved = stamp(&world, FIRST, A);
    let key = world.key(SECOND).unwrap();
    let initial = live(&world);
    assert!(world.restore_entity(entity.clone()).is_err());
    assert_eq!(live(&world), initial);

    assert!(world.despawn(key));
    assert_eq!(live(&world), initial[..2]);
    assert_eq!(stamp(&world, FIRST, A), moved);
    assert!(!world.despawn(key));
    assert_eq!(world.restore_entity(entity).unwrap(), SECOND);
    assert_ne!(stamp(&world, SECOND, A), old);
    assert!(!world.despawn(key));
    assert_eq!(stamp(&world, FIRST, A), moved);
}

#[test]
fn whole_world_restores_refresh_stamps_after_validation_and_unload() {
    let mut world = loaded_world(0.0);
    let old = live(&world);
    let data = world.world_data();
    let snapshot = world.snapshot();
    let mismatched = loaded_world(0.5).snapshot();
    let called = Cell::new(false);
    let mut bad = data.clone();
    bad.entities[0].components[0].fields = vec![("value".into(), Value::F64(-1.0))];
    assert!(world
        .restore_world_data_with(&bad, |_| called.set(true))
        .is_err());
    assert!(!called.get());
    assert!(world.restore_snapshot(&mismatched).is_err());
    assert_eq!(live(&world), old);
    assert_eq!(world.world_data(), data);

    world
        .restore_world_data_with(&data, |previous| {
            called.set(true);
            assert_eq!(live(previous), old);
        })
        .unwrap();
    assert!(called.get());
    let restored = live(&world);
    assert_eq!(restored.len(), old.len());
    for (&(id, ty, stamp), &(prev_id, prev_ty, prev_stamp)) in restored.iter().zip(&old) {
        assert_eq!((id, ty), (prev_id, prev_ty));
        assert_ne!(stamp, prev_stamp);
    }
    world.restore_snapshot(&snapshot).unwrap();
    assert_ne!(live(&world), restored);
    assert_eq!(world.world_data(), data);
}

#[test]
fn prefab_revert_preserves_shared_mounts_and_clears_deleted_members() {
    let mut world = catalog(0.0).create_world();
    let mut child = entity(SECOND, &[B]);
    child
        .components
        .push(ComponentData::from_component(&Parent { entity: FIRST }));
    let full = WorldData {
        entities: vec![entity(FIRST, &[A]), child],
        ..WorldData::default()
    };
    let first = instantiate_prefab(&mut world, &full, Some("fixture.prefab.json")).unwrap();
    let (root, child) = (first[0].1, first[1].1);
    let old_key = world.key(root);
    let root_stamp = stamp(&world, root, A);
    let child_stamp = stamp(&world, child, B);
    let mut only_root = full.clone();
    only_root.entities.pop();
    revert_prefab(&mut world, &only_root, root).unwrap();
    assert_ne!(world.key(root), old_key);
    assert_eq!(stamp(&world, root, A), root_stamp);
    assert_eq!(world.f32_attachment_stamp(child, B), None);

    let remapped = revert_prefab(&mut world, &full, root).unwrap();
    let new_child = remapped[1].1;
    assert_eq!(remapped[0].1, root);
    assert_ne!(new_child, child);
    assert_ne!(stamp(&world, new_child, B), child_stamp);
    assert_eq!(stamp(&world, root, A), root_stamp);
}

#[test]
fn journal_replay_rebuilds_runtime_stamps_without_changing_replayed_state() {
    let mut world = loaded_world(0.0);
    let initial = world.snapshot();
    let plan = world.plan(reattach());
    let mut journal = Journal::new();
    world.apply_logged(&plan, &mut journal).unwrap();
    let final_state = world.world_data();
    let old = live(&world);
    let expected_hash = world.state_hash();
    let hash = journal.replay(&mut world, &initial).unwrap();
    assert_eq!(hash, expected_hash);
    assert_eq!(world.world_data(), final_state);
    assert_ne!(live(&world), old);
}
