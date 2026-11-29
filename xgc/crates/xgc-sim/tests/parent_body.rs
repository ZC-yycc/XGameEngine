//! 子实体的刚体位置：旧端用**世界变换**建体（`body_from_scene(def, world)`），
//! 迁移世界里子实体的 `GlobalTransform` 初始等于局部值，需要运行期按父链合成。
//!
//! 这条测试钉的是「刚体建在子实体的世界位置、而不是局部位置」：父节点在 (-5,0.5,0)，
//! 子节点局部 (0,1.05,0) / 缩放 0.8（世界 (-5,1.55,0) 半高 0.4），箱子从 (-5,5,0)
//! 落下，应当停在世界顶面 1.95 上方；若刚体错误地建在局部 (0,1.05,0)，箱子会一直
//! 往下掉（x=-5 处没有别的碰撞体）。

use xgc_base::{EntityId, EntityKey};
use xgc_sim::{RapierWorld, Simulation, FIXED_DT};
use xgc_world::{
    CharacterController, Command, Component, GlobalTransform, Parent, PhysicsBody, Transform,
    Velocity, World,
};

fn body(kind: &str, shape: &str) -> PhysicsBody {
    PhysicsBody {
        kind: kind.to_string(),
        shape: shape.to_string(),
        ..PhysicsBody::default()
    }
}

fn transform(position: [f32; 3], scale: [f32; 3]) -> (Transform, GlobalTransform) {
    (
        Transform {
            position,
            scale,
            ..Transform::default()
        },
        GlobalTransform {
            position,
            scale,
            ..GlobalTransform::default()
        },
    )
}

#[test]
fn child_body_is_built_at_its_world_position() {
    let mut world = World::new();
    let (parent_transform, parent_global) = transform([-5.0, 0.5, 0.0], [1.0; 3]);
    let parent = world.spawn((parent_transform, parent_global, body("static", "auto")));
    let parent_id = world.entity(parent).expect("父实体存在");
    let (child_transform, child_global) = transform([0.0, 1.05, 0.0], [0.8; 3]);
    world.spawn((
        child_transform,
        child_global,
        Parent { entity: parent_id },
        body("static", "auto"),
    ));
    let (crate_transform, crate_global) = transform([-5.0, 5.0, 0.0], [1.0; 3]);
    let falling = world.spawn((
        crate_transform,
        crate_global,
        Velocity::default(),
        body("dynamic", "auto"),
    ));

    let mut simulation = Simulation::new(world);
    for _ in 0..240 {
        simulation.step_with(Vec::new(), |_| {}).expect("步进失败");
    }
    let position = simulation
        .world()
        .get::<Transform>(falling)
        .expect("箱子存在")
        .position;
    assert!(
        (position[1] - 2.45).abs() < 0.05,
        "箱子应停在世界顶面 1.95 之上（中心 2.45），实际 {:?}",
        position
    );
}

fn dynamic_ball() -> PhysicsBody {
    PhysicsBody {
        radius: 0.1,
        gravity_scale: 0.0,
        ..body("dynamic", "ball")
    }
}

fn position_at(world: &World, key: EntityKey, expected: [f32; 3]) {
    let actual = world.get::<Transform>(key).unwrap().position;
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 1e-4),
        "局部位置预期 {expected:?}，实际 {actual:?}"
    );
}

#[test]
fn dynamic_child_uses_current_affine_parent_chain_without_global_cache() {
    let mut world = World::new();
    let root = world.spawn((Transform {
        position: [10.0, 4.0, -2.0],
        scale: [2.0, 1.0, 1.0],
        ..Transform::default()
    },));
    let root_id = world.entity(root).unwrap();
    let angle = std::f32::consts::FRAC_PI_8;
    let pivot = world.spawn((
        Transform {
            rotation: [0.0, angle.sin(), 0.0, angle.cos()],
            ..Transform::default()
        },
        Parent { entity: root_id },
        GlobalTransform::default(),
    ));
    let pivot_id = world.entity(pivot).unwrap();
    let scale = [0.25, 0.5, 0.75];
    let child = world.spawn((
        Transform {
            position: [1.0, 0.0, 0.0],
            scale,
            ..Transform::default()
        },
        Parent { entity: pivot_id },
        Velocity::default(),
        dynamic_ball(),
    ));
    let child_id = world.entity(child).unwrap();
    let mut rapier = RapierWorld::new();
    world.queue_body_velocity(child_id, [60.0, 0.0, 0.0]);
    rapier.step(&mut world, FIXED_DT);
    // 世界点 = (10 + √2(x+z), 4+y, -2 + (z-x)/√2)。世界 +X 一米映到局部 X、Z。
    let offset = std::f32::consts::FRAC_1_SQRT_2 * 0.5;
    position_at(&world, child, [1.0 + offset, 0.0, offset]);

    let plan = world.plan(vec![Command::RemoveComponent {
        entity: pivot_id,
        component: GlobalTransform::ID,
    }]);
    world.apply(&plan).unwrap();
    let current_pivot = world.key(pivot_id).unwrap();
    assert_ne!(current_pivot, pivot);
    world.get_mut::<Transform>(current_pivot).unwrap().position[1] = 2.0;
    rapier.step(&mut world, FIXED_DT);
    position_at(&world, child, [1.0 + 2.0 * offset, -2.0, 2.0 * offset]);
    assert_eq!(world.get::<Transform>(child).unwrap().scale, scale);
    assert_eq!(
        world.get::<Velocity>(child).unwrap().linear,
        [60.0, 0.0, 0.0]
    );
    assert_eq!(rapier.body_patch_count(), 0);
}

#[test]
fn dynamic_child_uses_the_current_step_character_parent_position() {
    let mut world = World::new();
    let character = world.spawn((
        Transform::default(),
        CharacterController::default(),
        Velocity {
            linear: [60.0, 0.0, 0.0],
        },
    ));
    let character_id = world.entity(character).unwrap();
    let child = world.spawn((
        Transform {
            position: [0.0, 5.0, 8.0],
            ..Transform::default()
        },
        Parent {
            entity: character_id,
        },
        dynamic_ball(),
    ));
    let mut simulation = Simulation::new(world);
    for step in 1..=2 {
        simulation.step(Vec::new()).unwrap();
        let world = simulation.world();
        let parent = world.get::<Transform>(character).unwrap().position;
        assert!(
            (parent[0] - step as f32).abs() < 1e-4,
            "角色位置 {parent:?}"
        );
        // 远处子球无接触、无重力，在 Rapier 的世界坐标保持初始位置。
        position_at(world, child, [-parent[0], 5.0 - parent[1], 8.0 - parent[2]]);
    }
}

#[test]
fn invalid_parent_edges_keep_body_links_and_resolve_again_on_reparent() {
    for missing_parent in [true, false] {
        let mut world = World::new();
        let parent = world.spawn((Velocity::default(),));
        let parent_id = if missing_parent {
            EntityId::from_raw(999)
        } else {
            world.entity(parent).unwrap()
        };
        let child = world.spawn((
            Transform {
                position: [2.0, 4.0, 0.0],
                ..Transform::default()
            },
            Parent { entity: parent_id },
            dynamic_ball(),
        ));
        // 后续刚体的速度通过签名索引命中链接，缺父不能只在链接表里跳过子体。
        let sibling = world.spawn((
            Transform {
                position: [0.0, 9.0, 0.0],
                ..Transform::default()
            },
            dynamic_ball(),
        ));
        let child_id = world.entity(child).unwrap();
        let sibling_id = world.entity(sibling).unwrap();
        let new_parent = world.spawn((Transform {
            position: [10.0, 0.0, 0.0],
            ..Transform::default()
        },));
        let new_parent_id = world.entity(new_parent).unwrap();
        let mut rapier = RapierWorld::new();
        world.queue_body_velocity(child_id, [60.0, 0.0, 0.0]);
        world.queue_body_velocity(sibling_id, [0.0, 60.0, 0.0]);
        rapier.step(&mut world, FIXED_DT);
        position_at(&world, child, [3.0, 4.0, 0.0]);
        position_at(&world, sibling, [0.0, 10.0, 0.0]);

        world.get_mut::<Parent>(child).unwrap().entity = new_parent_id;
        rapier.step(&mut world, FIXED_DT);
        position_at(&world, child, [-6.0, 4.0, 0.0]);
        position_at(&world, sibling, [0.0, 11.0, 0.0]);
        assert_eq!(rapier.body_patch_count(), 0);
    }
}

#[test]
fn a_parent_cycle_falls_back_and_does_not_poison_the_next_step() {
    let mut world = World::new();
    let a = world.spawn((
        Transform {
            position: [10.0, 0.0, 0.0],
            ..Transform::default()
        },
        Parent::default(),
    ));
    let a_id = world.entity(a).unwrap();
    let b = world.spawn((Transform::default(), Parent { entity: a_id }));
    let b_id = world.entity(b).unwrap();
    world.get_mut::<Parent>(a).unwrap().entity = b_id;
    let child = world.spawn((
        Transform {
            position: [2.0, 4.0, 0.0],
            ..Transform::default()
        },
        Parent { entity: a_id },
        dynamic_ball(),
    ));
    let child_id = world.entity(child).unwrap();
    let mut rapier = RapierWorld::new();
    world.queue_body_velocity(child_id, [60.0, 0.0, 0.0]);
    rapier.step(&mut world, FIXED_DT);
    position_at(&world, child, [3.0, 4.0, 0.0]);

    world.get_mut::<Parent>(a).unwrap().entity = EntityId::from_raw(999);
    rapier.step(&mut world, FIXED_DT);
    position_at(&world, child, [-6.0, 4.0, 0.0]);
}
