//! S2 的仿真与离屏计量共用同一份实体插入顺序和碰撞体。
use xgc_base::EntityKey;
use xgc_world::{GlobalTransform, PhysicsBody, Transform, Velocity, World};

pub(super) const WARMUP_STEPS: u64 = 18;
pub(super) const MID_BOXES: usize = 5000;
pub(super) const MID_COLUMNS: usize = 100;

pub(super) fn yard(dynamic: usize, columns: usize) -> (World, EntityKey) {
    let mut world = World::new();
    let mut first_box = None;
    let fixed = PhysicsBody {
        kind: "static".into(),
        shape: "cuboid".into(),
        half_extents: [1.25, 0.25, 1.25],
        ..PhysicsBody::default()
    };
    let obstacle = PhysicsBody {
        half_extents: [0.2, 0.4, 0.2],
        ..fixed.clone()
    };
    let moving = PhysicsBody {
        shape: "cuboid".into(),
        ..PhysicsBody::default()
    };

    // 按格子登记，固定实体 ID 和碰撞体插入顺序。盒子离开地面落下，避免量到空接触场景。
    for index in 0..dynamic {
        let x = (index % columns) as f32 * 3.0;
        let z = (index / columns) as f32 * 3.0;
        spawn_fixed(&mut world, [x, -0.25, z], &fixed);
        for [dx, dz] in [[-1.0, -1.0], [-1.0, 1.0], [1.0, -1.0]] {
            spawn_fixed(&mut world, [x + dx, 0.4, z + dz], &obstacle);
        }
        let transform = Transform {
            position: [x, 0.63 + (index % 7) as f32 * 0.013, z],
            ..Transform::default()
        };
        let global = GlobalTransform::from_local(&transform);
        let key = world.spawn((transform, global, Velocity::default(), moving.clone()));
        first_box.get_or_insert(key);
    }
    (world, first_box.unwrap())
}

fn spawn_fixed(world: &mut World, position: [f32; 3], body: &PhysicsBody) {
    let transform = Transform {
        position,
        ..Transform::default()
    };
    let global = GlobalTransform::from_local(&transform);
    world.spawn((transform, global, body.clone()));
}
