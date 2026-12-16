//! 脚本物理 API 到 Rapier 固定步的整合：会话重力、力 / 冲量 / 力矩与碰撞层。
//!
//! 所有输入由 Lua 登记，下一物理步才生效；这里用零重力、向上冲量和绕 Z 轴力矩
//! 分别证明三类输入真的进入了 Rapier，而不是只写进命令队列。

use std::path::PathBuf;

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
