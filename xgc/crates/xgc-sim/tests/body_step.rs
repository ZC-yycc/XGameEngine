//! 刚体运动只由求解器写回。快照恢复和借列即便不变更世界修订号，也必须刷新建体输入。

use xgc_sim::{RapierWorld, Schedule, System, VelocitySystem, FIXED_DT};
use xgc_world::{CharacterController, Component, PhysicsBody, Transform, Velocity, World};

fn moving(kind: &str) -> (Transform, Velocity, PhysicsBody) {
    (
        Transform::default(),
        Velocity {
            linear: [2.0, 0.0, 0.0],
        },
        PhysicsBody {
            kind: kind.into(),
            ..PhysicsBody::default()
        },
    )
}

#[test]
fn velocity_integrates_only_free_and_kinematic_targets() {
    for threads in [1, 4] {
        let mut world = World::new();
        let (pose, speed, _) = moving("dynamic");
        let free = world.spawn((pose, speed));
        let character = world.spawn((pose, speed, CharacterController::default()));
        let dynamic = world.spawn(moving("dynamic"));
        let fixed = world.spawn(moving("static"));
        let kinematic = world.spawn(moving("kinematic"));
        let epoch = world.physics_body_epoch();
        VelocitySystem::new(threads).run(&mut world, 0.25);
        for key in [free, kinematic] {
            assert_eq!(world.get::<Transform>(key).unwrap().position[0], 0.5);
        }
        for key in [dynamic, fixed, character] {
            assert_eq!(world.get::<Transform>(key).unwrap().position[0], 0.0);
        }
        assert_eq!(world.physics_body_epoch(), epoch);
    }
}

#[test]
fn only_built_bodies_receive_gravity_and_no_floor_is_invented() {
    let mut world = World::new();
    world.set_physics_gravity([0.0, -4.0, 0.0]);
    let body = PhysicsBody {
        gravity_scale: 0.5,
        ..PhysicsBody::default()
    };
    let missing = world.spawn((Velocity::default(), body.clone()));
    let falling = world.spawn((Transform::default(), Velocity::default(), body));
    let mut schedule = Schedule::default_schedule(1);
    schedule.run(&mut world, FIXED_DT);
    assert_eq!(world.get::<Velocity>(missing).unwrap().linear, [0.0; 3]);
    assert!(world.get::<Transform>(falling).unwrap().position[1] < 0.0);
    assert!((world.get::<Velocity>(falling).unwrap().linear[1] + 2.0 * FIXED_DT).abs() < 1e-6);
}

fn restore_and_step(restore: fn(&mut World)) {
    let mut world = World::new();
    let key = world.spawn(moving("dynamic"));
    let id = world.entity(key).unwrap();
    let revision = world.revision();
    let mut physics = RapierWorld::new();
    physics.step(&mut world, FIXED_DT);
    let before = world.get::<Transform>(key).unwrap().position[1];
    restore(&mut world);
    assert_eq!(world.revision(), revision);
    let current = world.key(id).unwrap();
    assert_ne!(current, key);
    physics.step(&mut world, FIXED_DT);
    assert!(world.get::<Transform>(current).unwrap().position[1] < before);
    assert_eq!(physics.body_patch_count(), 1);
    assert_eq!(physics.rebuild_count(), 1);
}

#[test]
fn restored_snapshot_rebinds_body_at_same_revision() {
    restore_and_step(|world| world.restore_snapshot(&world.snapshot()).unwrap());
}

#[test]
fn restored_document_rebinds_body_at_same_revision() {
    restore_and_step(|world| world.restore_world_data(&world.world_data()).unwrap());
}

#[test]
fn returned_body_column_applies_edits_without_a_revision_change() {
    let mut world = World::new();
    let key = world.spawn(moving("dynamic"));
    let mut physics = RapierWorld::new();
    physics.step(&mut world, FIXED_DT);
    let before = world.get::<Transform>(key).unwrap().position;
    let mut writes = world.extract_writes(&[PhysicsBody::ID]);
    writes.get_mut::<PhysicsBody>(key).unwrap().kind = "static".into();
    world.restore_writes(writes);
    physics.step(&mut world, FIXED_DT);
    assert_eq!(world.get::<Transform>(key).unwrap().position, before);
    assert_eq!(physics.body_patch_count(), 1);
}

#[test]
fn temporarily_missing_body_inputs_are_removed_then_rebound() {
    for input in [PhysicsBody::ID, Transform::ID] {
        let mut world = World::new();
        let key = world.spawn(moving("dynamic"));
        let mut physics = RapierWorld::new();
        physics.ensure_built(&world);
        let writes = world.extract_writes(&[input]);
        physics.ensure_built(&world);
        assert_eq!(physics.body_patch_count(), 1);
        world.restore_writes(writes);
        physics.step(&mut world, FIXED_DT);
        assert_eq!(physics.body_patch_count(), 2);
        assert!(world.get::<Transform>(key).unwrap().position[1] < 0.0);
    }
}

#[test]
fn changing_gravity_wakes_a_supported_box() {
    let mut world = World::new();
    let (mut floor, _, fixed) = moving("static");
    floor.position[1] = -1.0;
    world.spawn((floor, fixed));
    let key = world.spawn(moving("dynamic"));
    let mut physics = RapierWorld::new();
    for _ in 0..18 {
        physics.step(&mut world, FIXED_DT);
    }
    assert!(world.is_physics_sleeping(key));
    let before = world.get::<Transform>(key).unwrap().position[1];
    world.set_physics_gravity([0.0, 9.81, 0.0]);
    physics.step(&mut world, FIXED_DT);
    assert!(!world.is_physics_sleeping(key));
    assert!(world.get::<Transform>(key).unwrap().position[1] > before);
}
