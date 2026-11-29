use std::{f32::consts::FRAC_1_SQRT_2, path::PathBuf};

use xgc_base::EntityId;
use xgc_host::{asset_paths, ScriptedRunner};
use xgc_world::{
    ComponentData, EntityData, GlobalTransform, Parent, PhysicsBody, Script, Transform, Velocity,
    World, WorldData,
};

const CHILD: EntityId = EntityId::from_raw(1);
const PIVOT: EntityId = EntityId::from_raw(2);
const PARENT: EntityId = EntityId::from_raw(3);
const CHILD_SCALE: [f32; 3] = [0.25, 0.5, 0.75];
const CHILD_ROTATION: [f32; 4] = [FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2];

struct ScriptRoot(PathBuf);

impl Drop for ScriptRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn world() -> World {
    let child = Transform {
        position: [2.0, 1.0, 3.0],
        rotation: CHILD_ROTATION,
        scale: CHILD_SCALE,
    };
    let pivot = Transform {
        position: [1.0, 2.0, 1.0],
        rotation: [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2],
        ..Transform::default()
    };
    let parent = Transform {
        position: [10.0, 4.0, -2.0],
        rotation: [0.0, FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2],
        scale: [2.0; 3],
    };
    let ball = ComponentData::from_component(&PhysicsBody {
        shape: "ball".into(),
        radius: 0.125,
        gravity_scale: 0.0,
        ..PhysicsBody::default()
    });
    let velocity = ComponentData::from_component(&Velocity::default());
    let data = WorldData {
        next_id: 4,
        entities: vec![
            // 子刚体 ID 更小，中间转轴没有刚体。按 ID 回写会读到父刚体上一帧的位置。
            EntityData {
                id: CHILD,
                revision: 0,
                components: vec![
                    ComponentData::from_component(&child),
                    ComponentData::from_component(&GlobalTransform::from_local(&child)),
                    ComponentData::from_component(&Parent { entity: PIVOT }),
                    ball.clone(),
                    velocity.clone(),
                    ComponentData::from_component(&Script {
                        paths: vec!["parent_body.lua".into()],
                    }),
                ],
            },
            EntityData {
                id: PIVOT,
                revision: 0,
                components: vec![
                    ComponentData::from_component(&pivot),
                    ComponentData::from_component(&GlobalTransform::from_local(&pivot)),
                    ComponentData::from_component(&Parent { entity: PARENT }),
                ],
            },
            EntityData {
                id: PARENT,
                revision: 0,
                components: vec![
                    ComponentData::from_component(&parent),
                    ComponentData::from_component(&GlobalTransform::from_local(&parent)),
                    ball,
                    velocity,
                ],
            },
        ],
        ..WorldData::default()
    };
    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    world
}

#[track_caller]
fn assert_near<const N: usize>(step: usize, field: &str, actual: [f32; N], expected: [f32; N]) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(actual, expected)| (actual - expected).abs() < 1e-4),
        "第 {step} 步 {field}：预期 {expected:?}，实得 {actual:?}"
    );
}

#[track_caller]
fn assert_rotation(step: usize, field: &str, actual: [f32; 4], expected: [f32; 4]) {
    let dot: f32 = actual.into_iter().zip(expected).map(|(a, b)| a * b).sum();
    assert_near(step, field, actual.map(|v| v * dot.signum()), expected);
}

#[test]
fn lua_velocity_preserves_solver_poses_through_dynamic_parent_writeback() {
    let scripts = ScriptRoot(
        std::env::temp_dir().join(format!("xgc_host_parent_body_{}", std::process::id())),
    );
    std::fs::create_dir_all(&scripts.0).unwrap();
    std::fs::write(
        scripts.0.join("parent_body.lua"),
        r#"
        function start(ctx)
            set_velocity(ctx, 3, 60, 0, 0)
            set_velocity(ctx, self_id(ctx), 0, 120, 0)
        end
        "#,
    )
    .unwrap();
    let world = world();
    let child = world.key(CHILD).unwrap();
    let pivot = world.key(PIVOT).unwrap();
    let parent = world.key(PARENT).unwrap();
    let mut runner = ScriptedRunner::with_assets(world, asset_paths(Some(&scripts.0), &[])).0;

    // 首步物理先执行，start 只写一次速度，后两步都由求解器自然推进。
    runner.step().unwrap();
    assert_eq!(runner.script_count(), 1);
    let first_world = runner
        .world()
        .get::<GlobalTransform>(child)
        .unwrap()
        .position;

    for (step, offset) in [(2, 1.0), (3, 2.0)] {
        runner.step().unwrap();
        let world = runner.world();
        let local = world.get::<Transform>(child).unwrap();
        let global = world.get::<GlobalTransform>(child).unwrap();
        let parent = world.get::<GlobalTransform>(parent).unwrap();
        let pivot = world.get::<GlobalTransform>(pivot).unwrap();

        // 父移动后，转轴把子局部 (x,y,z) 映为世界 (12+offset+2z, 8+2x, -4+2y)。
        // 子体的求解器在世界 Y 上独立前进，每步 2 米，位置不随父的世界 X 平移。
        assert_near(
            step,
            "父刚体世界位置",
            parent.position,
            [10.0 + offset, 4.0, -2.0],
        );
        assert_near(
            step,
            "转轴世界位置",
            pivot.position,
            [12.0 + offset, 8.0, -4.0],
        );
        assert_near(
            step,
            "子刚体局部位置",
            local.position,
            [2.0 + offset, 1.0, 3.0 - offset / 2.0],
        );
        assert_near(
            step,
            "子刚体世界位置",
            global.position,
            [18.0, 12.0 + 2.0 * offset, -2.0],
        );
        assert_rotation(step, "子刚体局部旋转", local.rotation, CHILD_ROTATION);
        // Ry(90°) · Rz(90°) · Rx(90°) 是绕 (1,1,0) 轴转 180°。
        assert_rotation(
            step,
            "子刚体世界旋转",
            global.rotation,
            [FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.0, 0.0],
        );
        assert_eq!(local.scale, CHILD_SCALE);
        assert_eq!(global.scale, [0.5, 1.0, 1.5]);
    }
    assert_near(
        1,
        "速度指令尚未积分的子刚体世界位置",
        first_world,
        [18.0, 12.0, -2.0],
    );
}
