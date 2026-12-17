//! 存档纯模型与物理恢复队列回归。
//!
//! 这里钉住三件不允许在宿主或落盘层各自复制的事：存档体检与排序的唯一规则、
//! 变量表“读档替换而不是合并”的语义、以及刚体恢复队列只是一次性瞬态数据。

use xgc_base::EntityId;
use xgc_world::{
    BodyMotionHandle, BodyMotionProvider, BodyMotionState, EntityState, SaveGame, SaveValue,
    SaveVars, Transform, World,
};

fn entity(id: u64, position: [f32; 3], rotation: [f32; 4]) -> EntityState {
    EntityState {
        id,
        position,
        rotation,
        scale: [1.0; 3],
        linear_velocity: [0.0; 3],
        angular_velocity: [0.0; 3],
        vars: Default::default(),
    }
}

#[test]
fn save_validation_sorts_entities_and_rejects_bad_data() {
    let mut save = SaveGame::new();
    save.entities = vec![
        entity(2, [2.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]),
        entity(1, [1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]),
    ];
    save.vars.insert("hp".into(), SaveValue::Number(10.0));
    save.validated().unwrap();
    assert_eq!(
        save.entities.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(
        save.entity(EntityId::from_raw(2)).unwrap().position,
        [2.0, 0.0, 0.0]
    );

    // 四元数容差 1e-3（|q|² 而不是 |q|），接近单位长度仍接受。
    let mut near_unit = SaveGame::new();
    let mut e = entity(3, [0.0; 3], [0.0, 0.0, 0.0, 1.0004]);
    e.linear_velocity = [1.0, 2.0, 3.0];
    near_unit.entities.push(e);
    near_unit.validated().unwrap();

    let mut wrong_version = SaveGame::new();
    wrong_version.format_version = 2;
    assert!(wrong_version.validated().is_err());

    let mut bad_position = SaveGame::new();
    bad_position
        .entities
        .push(entity(4, [f32::NAN, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]));
    assert!(bad_position.validated().is_err());

    let mut bad_rotation = SaveGame::new();
    bad_rotation
        .entities
        .push(entity(5, [0.0; 3], [0.0, 0.0, 0.0, 2.0]));
    assert!(bad_rotation.validated().is_err());

    let mut bad_vars = SaveGame::new();
    bad_vars
        .vars
        .insert("bad".into(), SaveValue::Number(f64::INFINITY));
    assert!(bad_vars.validated().is_err());

    let mut bad_entity_vars = SaveGame::new();
    let mut e = entity(6, [0.0; 3], [0.0, 0.0, 0.0, 1.0]);
    e.vars.insert("bad".into(), SaveValue::Number(f64::NAN));
    bad_entity_vars.entities.push(e);
    assert!(bad_entity_vars.validated().is_err());
}

#[test]
fn save_vars_replace_instead_of_merging_and_clear_by_scope() {
    let mut vars = SaveVars::default();
    assert!(vars.set_global("level", SaveValue::Number(2.0)));
    assert!(vars.set_global("name", SaveValue::Text("起点".into())));
    assert!(!vars.set_global("nan", SaveValue::Number(f64::NAN)));
    assert!(vars.set_entity(EntityId::from_raw(0), "hp", SaveValue::Number(30.0)));
    assert!(vars.set_entity(EntityId::from_raw(7), "flag", SaveValue::Bool(true)));
    assert!(!vars.set_entity(
        EntityId::from_raw(7),
        "inf",
        SaveValue::Number(f64::INFINITY)
    ));

    let mut save = SaveGame::new();
    save.entities
        .push(entity(0, [0.0; 3], [0.0, 0.0, 0.0, 1.0]));
    save.entities
        .push(entity(7, [0.0; 3], [0.0, 0.0, 0.0, 1.0]));
    vars.write_into(&mut save);
    assert_eq!(
        save.entities[0].vars.get("hp"),
        Some(&SaveValue::Number(30.0))
    );
    assert_eq!(
        save.entities[1].vars.get("flag"),
        Some(&SaveValue::Bool(true))
    );
    assert_eq!(save.vars.get("level"), Some(&SaveValue::Number(2.0)));

    // 读档前故意塞入旧键与悬空实体：read_from 必须整表替换，不能残留。
    let mut target = SaveVars::default();
    assert!(target.set_global("stale", SaveValue::Bool(true)));
    assert!(target.set_entity(EntityId::from_raw(99), "old", SaveValue::Number(1.0)));
    target.read_from(&save);
    assert!(target.global("stale").is_none());
    assert!(target.entity(EntityId::from_raw(99), "old").is_none());
    assert_eq!(target.global("name"), Some(&SaveValue::Text("起点".into())));
    assert_eq!(
        target.entity(EntityId::from_raw(0), "hp"),
        Some(&SaveValue::Number(30.0))
    );

    target.clear_entity(EntityId::from_raw(0));
    assert!(target.entity(EntityId::from_raw(0), "hp").is_none());
    assert_eq!(
        target.entity(EntityId::from_raw(7), "flag"),
        Some(&SaveValue::Bool(true))
    );
    target.clear_entities();
    assert!(target.per_entity.is_empty());
    assert!(
        target.global("name").is_some(),
        "切场景只清实体变量，全局变量保留"
    );
}

struct FixedMotion(BodyMotionState);

impl BodyMotionProvider for FixedMotion {
    fn body_motion(&self, _entity: EntityId) -> Option<BodyMotionState> {
        Some(self.0)
    }
}

#[test]
fn body_restore_queue_drains_once_and_is_cleared_on_world_restore() {
    let mut world = World::new();
    let key = world.spawn((Transform::default(),));
    let id = world.entity(key).unwrap();
    let saved_transform = Transform {
        position: [1.0, 2.0, 3.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };
    world.queue_body_restore(id, saved_transform, [4.0, 5.0, 6.0], [0.5, 0.0, -0.5]);
    // 不存在的实体不入队。
    world.queue_body_restore(
        EntityId::from_raw(999),
        Transform::default(),
        [0.0; 3],
        [0.0; 3],
    );

    let drained: Vec<_> = world.drain_body_restores().collect();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].entity, id);
    assert_eq!(drained[0].key, key);
    assert_eq!(drained[0].transform, saved_transform);
    assert_eq!(drained[0].linear, [4.0, 5.0, 6.0]);
    assert_eq!(drained[0].angular, [0.5, 0.0, -0.5]);
    assert_eq!(world.drain_body_restores().count(), 0);

    // 世界数据恢复清空待恢复队列与后端句柄，避免把旧场景状态带进新场景。
    world.queue_body_restore(id, saved_transform, [0.0; 3], [0.0; 3]);
    let data = world.world_data();
    world.restore_world_data(&data).unwrap();
    assert_eq!(world.drain_body_restores().count(), 0);

    let new_key = world.spawn((Transform::default(),));
    let new_id = world.entity(new_key).unwrap();
    world.queue_body_restore(new_id, saved_transform, [0.0; 3], [0.0; 3]);
    let snapshot = world.snapshot();
    world.restore_snapshot(&snapshot).unwrap();
    assert_eq!(world.drain_body_restores().count(), 0);

    let expected = BodyMotionState {
        linear: [1.0, 2.0, 3.0],
        angular: [4.0, 5.0, 6.0],
    };
    world.set_body_motion_handle(BodyMotionHandle::new(std::sync::Arc::new(FixedMotion(
        expected,
    ))));
    assert_eq!(world.body_motion(new_id), Some(expected));
    world.clear_body_motion_handle();
    assert_eq!(world.body_motion(new_id), None);
}
