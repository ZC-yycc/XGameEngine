//! 直接核对物理步的形状、持续接触和换场边界，查询本身不能改变仿真。
use xgc_sim::{ColliderSnapshot, Simulation};
use xgc_world::{CharacterController, PhysicsBody, Transform, World};

#[test]
fn samples_keep_built_geometry_across_scale_edits_and_expire_on_reload() {
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        PhysicsBody {
            kind: "static".into(),
            is_sensor: true,
            ..Default::default()
        },
    ));
    let other = world.spawn((Transform::default(), PhysicsBody::default()));
    let trigger = world.entity(key).unwrap();
    let body = world.entity(other).unwrap();
    let initial = world.world_data();
    let mut sim = Simulation::new(world);
    assert!(sim.collision_sample(trigger).is_none());
    for _ in 0..2 {
        sim.step(vec![]).unwrap();
        let before = sim.world().state_hash();
        let sample = sim.collision_sample(trigger).unwrap();
        assert_eq!(sample.peers.len(), 1);
        assert_eq!(sample.peers[0].0, body);
        assert!(sample.collider.sensor && !sample.peers[0].1.sensor);
        assert_eq!(sim.collision_sample(body).unwrap().peers[0].0, trigger);
        assert_eq!(sim.world().state_hash(), before);
        sim.world_mut().get_mut::<Transform>(key).unwrap().scale = [4.; 3];
        assert_eq!(
            ColliderSnapshot::read(sim.world(), key).unwrap().size(),
            [4.; 3]
        );
        assert_eq!(
            sim.collision_sample(trigger).unwrap().collider.size(),
            [1.; 3]
        );
    }
    sim.replace_scene(&initial, |_| {}).unwrap();
    assert!(sim.collision_sample(trigger).is_none());
    sim.step(vec![]).unwrap();
    assert_eq!(sim.collision_sample(trigger).unwrap().peers.len(), 1);
}

#[test]
fn solid_contacts_use_solver_pairs_and_character_has_its_own_capsule() {
    let mut world = World::new();
    let ground = world.spawn((
        Transform {
            position: [0., -0.5, 0.],
            scale: [16., 1., 16.],
            ..Default::default()
        },
        PhysicsBody {
            kind: "static".into(),
            ..Default::default()
        },
    ));
    let box_key = world.spawn((
        Transform {
            position: [0., 0.49, 0.],
            ..Default::default()
        },
        PhysicsBody::default(),
    ));
    let hero = world.spawn((
        Transform {
            position: [3., 0., 0.],
            ..Default::default()
        },
        CharacterController::default(),
    ));
    let ground = world.entity(ground).unwrap();
    let body = world.entity(box_key).unwrap();
    let capsule = ColliderSnapshot::read(&world, hero).unwrap();
    let hero = world.entity(hero).unwrap();
    let mut sim = Simulation::new(world);
    sim.step(vec![]).unwrap();
    let sample = sim.collision_sample(ground).unwrap();
    assert_eq!(sample.peers.len(), 1);
    assert_eq!(sample.peers[0].0, body);
    assert!(!sample.collider.sensor && !sample.peers[0].1.sensor);
    let character = sim.collision_sample(hero).unwrap();
    assert!(character.peers.is_empty());
    assert_eq!(character.collider.size(), capsule.size());
}
