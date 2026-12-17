//! 脚本物理 API 到 Rapier 固定步的整合：会话重力、力 / 冲量 / 力矩与碰撞层。
//!
//! 所有输入由 Lua 登记，下一物理步才生效；这里用零重力、向上冲量和绕 Z 轴力矩
//! 分别证明三类输入真的进入了 Rapier，而不是只写进命令队列。

use std::path::PathBuf;

use xgc_base::layer::{CollisionLayers, LayerIndex};
use xgc_base::{EntityId, EntityKey};
use xgc_host::ScriptedRunner;
use xgc_world::{CollisionLayer, PhysicsBody, Script, Transform, Velocity, World};

struct ScriptRoot(PathBuf);

impl ScriptRoot {
    fn new(name: &str, source: &str) -> Self {
        let root = Self(std::env::temp_dir().join(format!(
            "xgc_host_physics_api_{name}_{}",
            std::process::id()
        )));
        std::fs::create_dir_all(&root.0).unwrap();
        std::fs::write(root.0.join("physics.lua"), source).unwrap();
        root
    }

    fn runner(&self, world: World) -> ScriptedRunner {
        ScriptedRunner::with_assets(world, xgc_host::asset_paths(Some(&self.0), &[])).0
    }
}

impl Drop for ScriptRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 结构性命令（如挂 `CollisionLayer`）会推进实体代际，查询必须用当前键。
fn body_key(runner: &ScriptedRunner) -> EntityKey {
    runner
        .world()
        .key(EntityId::from_raw(0))
        .expect("世界里没有 body")
}

#[test]
fn lua_physics_inputs_reach_rapier_and_layers_update() {
    let root = ScriptRoot::new(
        "applied",
        r#"
        local step = 0
        function update(ctx)
            step = step + 1
            local me = self_id(ctx)
            if step == 1 then
                assert(has_physics(ctx, me) == true)
                assert(layer(ctx, me) == 0)
                set_gravity(ctx, 0, 0, 0)
                assert(gravity(ctx).x == 0 and gravity(ctx).y == 0 and gravity(ctx).z == 0)
                apply_force(ctx, me, 6, 0, 0)
            elseif step == 2 then
                assert(gravity(ctx).y == 0)
                apply_impulse(ctx, me, 0, 4, 0)
            elseif step == 3 then
                add_torque(ctx, me, 0, 0, 2)
                assert(set_layer(ctx, me, 9) == true)
            elseif step == 4 then
                assert(layer(ctx, me) == 9)
                assert(has_physics(ctx, 999999) == false)
            end
        end
        "#,
    );
    let mut world = World::new();
    world.spawn((
        Transform {
            position: [0.0, 10.0, 0.0],
            ..Transform::default()
        },
        PhysicsBody::default(),
        Velocity::default(),
        Script {
            paths: vec!["physics.lua".into()],
        },
    ));
    let mut runner = root.runner(world);

    // 默认调度是「物理固定步 → 脚本宿主阶段」；脚本本步登记的输入下一拍才生效。
    runner.step().unwrap();
    assert!(runner.world().physics_gravity().iter().all(|&v| v == 0.0));
    let gravity_fall = runner
        .world()
        .get::<Velocity>(body_key(&runner))
        .unwrap()
        .linear[1];
    assert!(gravity_fall < 0.0, "首步先吃默认重力：{gravity_fall}");

    runner.step().unwrap();
    let velocity_after_force = runner
        .world()
        .get::<Velocity>(body_key(&runner))
        .unwrap()
        .linear;
    assert!(
        velocity_after_force[0] > 0.0,
        "力应产生 +X 速度：{velocity_after_force:?}"
    );
    assert!(
        (velocity_after_force[1] - gravity_fall).abs() < 1e-5,
        "会话重力已设为 0，Y 速度不应继续变化：{velocity_after_force:?}"
    );

    runner.step().unwrap();
    let velocity_after_impulse = runner
        .world()
        .get::<Velocity>(body_key(&runner))
        .unwrap()
        .linear;
    assert!(
        velocity_after_impulse[1] > gravity_fall + 1.0,
        "向上冲量应产生 +Y 速度：{velocity_after_impulse:?}"
    );

    let rotation_before = runner
        .world()
        .get::<Transform>(body_key(&runner))
        .unwrap()
        .rotation;
    runner.step().unwrap();
    let rotation_after = runner
        .world()
        .get::<Transform>(body_key(&runner))
        .unwrap()
        .rotation;
    assert!(
        rotation_after != rotation_before,
        "力矩应改变刚体旋转：{rotation_before:?} -> {rotation_after:?}"
    );
    assert_eq!(
        runner
            .world()
            .get::<CollisionLayer>(body_key(&runner))
            .unwrap()
            .index
            .raw(),
        9
    );
}

#[test]
fn lua_raycast_reads_latest_rapier_state_and_respects_mask_and_self() {
    let root = ScriptRoot::new(
        "raycast",
        r#"
        local step = 0
        function update(ctx)
            step = step + 1
            if step == 1 then
                -- 自身（0 号实体，y=5）必须被排除；y=7 的传感器必须被忽略，命中落在
                -- 1 号目标（y=2 顶部 y=2.5）。方向故意不归一化，距离按单位方向算。
                local hit = raycast(ctx, 0, 10, 0, 0, -2, 0, 100)
                assert(hit.hit == true)
                assert(math.abs(hit.distance - 7.5) < 1e-3)
                assert(math.abs(hit.point.x) < 1e-3 and math.abs(hit.point.y - 2.5) < 1e-3 and math.abs(hit.point.z) < 1e-3)
                assert(hit.normal.y > 0.99 and math.abs(hit.normal.x) < 1e-3 and math.abs(hit.normal.z) < 1e-3)
                assert(hit.entity == 1, "entity=" .. tostring(hit.entity))
                assert(hit.is_sensor == false)

                -- 第 5 层（1 << 5）命中；第 6 层不命中。即使 0/5 层之间碰撞矩阵被关掉，
                -- 层掩码只看成员位。
                local masked = raycast_masked(ctx, 0, 10, 0, 0, -1, 0, 100, 32)
                assert(masked.hit == true and masked.entity == 1)
                local other = raycast_masked(ctx, 0, 10, 0, 0, -1, 0, 100, 64)
                assert(other.hit == false)
                assert(other.point.x == 0 and other.point.y == 0 and other.point.z == 0)
                assert(other.normal.x == 0 and other.normal.y == 1 and other.normal.z == 0)
                assert(other.distance == 0 and other.entity == 0 and other.is_sensor == false)

                local zero = raycast(ctx, 0, 10, 0, 0, 0, 0, 100)
                assert(zero.hit == false and zero.normal.y == 1)
                local negative = raycast(ctx, 0, 10, 0, 0, -1, 0, -1)
                assert(negative.hit == false)

                -- 命令下一固定步才结算；第 2 步的射线掩码必须读到新层号。
                assert(set_layer(ctx, 1, 9) == true)
            elseif step == 2 then
                local moved = raycast_masked(ctx, 0, 10, 0, 0, -1, 0, 100, 512)
                assert(moved.hit == true and moved.entity == 1)
                local old_layer = raycast_masked(ctx, 0, 10, 0, 0, -1, 0, 100, 32)
                assert(old_layer.hit == false and old_layer.entity == 0)
            end
        end
        "#,
    );
    let mut world = World::new();
    // 把 0 层与 5 层的碰撞矩阵互相清零，证明掩码射线不依赖矩阵。
    world.set_collision_layers(&CollisionLayers {
        masks: [(0, 0), (5, 0)].into(),
        ..CollisionLayers::default()
    });
    world.spawn((
        Transform {
            position: [0.0, 5.0, 0.0],
            ..Transform::default()
        },
        PhysicsBody {
            kind: "static".into(),
            shape: "cuboid".into(),
            half_extents: [1.0, 0.5, 1.0],
            ..PhysicsBody::default()
        },
        Script {
            paths: vec!["physics.lua".into()],
        },
    ));
    world.spawn((
        Transform {
            position: [0.0, 2.0, 0.0],
            ..Transform::default()
        },
        PhysicsBody {
            kind: "static".into(),
            shape: "cuboid".into(),
            half_extents: [1.0, 0.5, 1.0],
            ..PhysicsBody::default()
        },
        CollisionLayer {
            index: LayerIndex::new(5).unwrap(),
        },
    ));
    world.spawn((
        Transform {
            position: [0.0, 7.0, 0.0],
            ..Transform::default()
        },
        PhysicsBody {
            kind: "static".into(),
            shape: "cuboid".into(),
            half_extents: [1.0, 0.5, 1.0],
            is_sensor: true,
            ..PhysicsBody::default()
        },
    ));
    let mut runner = root.runner(world);
    runner.step().unwrap();
    runner.step().unwrap();
}
