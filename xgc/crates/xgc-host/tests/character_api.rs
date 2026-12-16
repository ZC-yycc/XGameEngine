//! 角色脚本 API 到 Rapier 固定步的整合：位移移动不施加重力、速度写入下一拍生效。
//!
//! `character_move` 是旧脚本的一次性位移语义。这里让角色从空中起步，先记录一次
//! 位移，再用同一脚本读回实际位移与三轴速度；脚本在固定步末运行，所以第一帧
//! 物理已先落了一次重力（`g·dt²`）。待结算位移那一拍必须跳过重力：如果实现把
//! 位移当速度交给竖直重力，Y 位移会再多出 `g·dt²`，速度会多出 `g·dt`。

use std::path::PathBuf;

use xgc_base::EntityId;
use xgc_host::ScriptedRunner;
use xgc_world::{CharacterController, Script, Transform, Velocity, World};

struct ScriptRoot(PathBuf);

impl ScriptRoot {
    fn new(name: &str, source: &str) -> Self {
        let root = Self(std::env::temp_dir().join(format!(
            "xgc_host_character_api_{name}_{}",
            std::process::id()
        )));
        std::fs::create_dir_all(&root.0).unwrap();
        std::fs::write(root.0.join("character.lua"), source).unwrap();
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

#[test]
fn lua_character_move_and_set_velocity_reach_the_fixed_step() {
    let root = ScriptRoot::new(
        "applied",
        r#"
        local step = 0
        function fixed_update(ctx)
            step = step + 1
            if step == 1 then
                local n = character_ground_normal(ctx)
                assert(math.abs(n.x) < 1e-6 and math.abs(n.y - 1.0) < 1e-6 and math.abs(n.z) < 1e-6)
                assert(character_is_sliding(ctx) == false)
                assert(character_move(ctx, 0.5, -0.25, 0.0) == nil)
            elseif step == 2 then
                local p = pos(ctx)
                -- 第一帧物理先用掉一拍重力，之后才是本次一次性位移。
                local expected_y = 5.0 - 9.81 * delta(ctx) * delta(ctx) - 0.25
                assert(math.abs(p.x - 0.5) < 1e-5 and math.abs(p.y - expected_y) < 1e-5 and math.abs(p.z) < 1e-6)
                local v = character_velocity(ctx)
                assert(math.abs(v.x - 0.5 / delta(ctx)) < 1e-3)
                assert(math.abs(v.y + 0.25 / delta(ctx)) < 1e-3)
                assert(math.abs(v.z) < 1e-6)
                assert(character_set_velocity(ctx, 2.0, 3.0, 4.0) == nil)
                set_gravity(ctx, 0.0, 0.0, 0.0)
            elseif step == 3 then
                local v = character_velocity(ctx)
                assert(math.abs(v.x - 2.0) < 1e-5)
                assert(math.abs(v.y - 3.0) < 1e-5)
                assert(math.abs(v.z - 4.0) < 1e-5)
                assert(character_set_velocity(ctx, 0.0, 0.0, 0.0) == nil)
            end
        end
        "#,
    );
    let mut world = World::new();
    world.spawn((
        Transform {
            position: [0.0, 5.0, 0.0],
            ..Transform::default()
        },
        CharacterController::default(),
        Velocity::default(),
        Script {
            paths: vec!["character.lua".into()],
        },
    ));
    let mut runner = root.runner(world);
    runner.step().unwrap();
    runner.step().unwrap();
    runner.step().unwrap();
    let key = runner.world().key(EntityId::from_raw(0)).unwrap();
    // 第 3 帧脚本先读回了上一拍写入的 [2,3,4]（Lua 断言），随后把速度清零；
    // 帧末命令提交后世界速度必须是清零值，证明 set_velocity 的三轴写入确实到了固定步。
    let velocity = runner.world().get::<Velocity>(key).unwrap().linear;
    assert!(
        velocity.iter().all(|value| value.abs() < 1e-6),
        "{velocity:?}"
    );
}
