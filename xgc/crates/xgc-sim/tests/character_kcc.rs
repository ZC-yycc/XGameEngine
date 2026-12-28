//! 角色横向移动接入 rapier `KinematicCharacterController` 的回归。
//!
//! 这些用例大多显式搭一条最小调度（`VelocitySystem` + `RapierPhysicsSystem`），不跑默认
//! 16 个系统：本文件关心的是"角色三轴位移各归谁"，混进动画 / 音频 / UI 会让断言分不清是
//! 哪一层的错。例外是三条默认调度用例（陡坡挤入 / 低台阶抬升 / 带刚体的角色不被角色阶段写）
//! ——它们专门钉系统**顺序**与归属。

use xgc_sim::{RapierPhysicsSystem, Schedule, VelocitySystem, FIXED_DT};
use xgc_world::{CharacterController, Command, PhysicsBody, Slope, Transform, Velocity, World};

/// 绕 Y 轴旋转 `degrees` 的四元数（`Transform.rotation` 是 `[x, y, z, w]`）。
fn yaw(degrees: f32) -> [f32; 4] {
    let half = degrees.to_radians() * 0.5;
    [0.0, half.sin(), 0.0, half.cos()]
}

fn step_times(world: &mut World, frames: usize) {
    let mut schedule = Schedule::new();
    schedule.add(VelocitySystem::default());
    schedule.add(RapierPhysicsSystem::default());
    for _ in 0..frames {
        schedule.run(world, FIXED_DT);
    }
}

/// 只给实体挂一个静态刚体（位置由实体自己的 `Transform` 决定）。
fn static_body(half: [f32; 3]) -> PhysicsBody {
    PhysicsBody {
        kind: "static".to_string(),
        shape: "cuboid".to_string(),
        half_extents: half,
        ..PhysicsBody::default()
    }
}

fn static_box(position: [f32; 3], half: [f32; 3], rotation: [f32; 4]) -> (Transform, PhysicsBody) {
    (
        Transform {
            position,
            rotation,
            ..Transform::default()
        },
        PhysicsBody {
            kind: "static".to_string(),
            shape: "cuboid".to_string(),
            half_extents: half,
            ..PhysicsBody::default()
        },
    )
}

#[test]
fn character_stops_at_a_wall_instead_of_passing_through() {
    let mut world = World::new();
    let character = world.spawn((
        Transform::default(),
        Velocity {
            linear: [6.0, 0.0, 0.0],
        },
        CharacterController::default(),
    ));
    let (wall_transform, wall_body) = static_box([2.0, 1.0, 0.0], [0.05, 1.0, 2.0], yaw(0.0));
    world.spawn((wall_transform, wall_body));
    step_times(&mut world, 30);
    let settled = world.get::<Transform>(character).unwrap().position[0];
    step_times(&mut world, 30);
    let transform = world.get::<Transform>(character).unwrap();
    // 墙在 x=2，墙面向内 0.05 → 角色半径 0.3 的胶囊中心停在 1.95 之前。
    assert!(
        transform.position[0] < 1.96,
        "角色穿墙了：x={}",
        transform.position[0]
    );
    assert!(
        transform.position[0] > 1.5,
        "角色根本没走到墙边：x={}",
        transform.position[0]
    );
    // 撞墙后水平速度按实际位移除以 dt 回写。KCC 的
    // `normal_nudge_factor` 每帧把角色沿墙法线推离一点点，反向分量在
    // "实际位移 / dt" 里会留成极小的负值（缺省 skin 0.02 时约 -0.002），
    // 所以这里钉"不再前进"而不是"精确等于 0"。
    let vx = world.get::<Velocity>(character).unwrap().linear[0];
    assert!(vx.abs() < 0.05, "撞墙后水平速度必须被压回接近 0：vx={vx}");
    // 贴墙站住之后不许再有任何漂移（朝墙继续推进、或沿法线慢慢退开都算回归）。
    assert!(
        (transform.position[0] - settled).abs() < 0.02,
        "贴墙后位置漂移了：30 帧时 {settled}，60 帧时 {}",
        transform.position[0]
    );
    assert!(vx <= 1e-3, "撞墙后不许再保留朝墙的推进分量：vx={vx}");
}

/// 斜放 20° 的墙必须让角色沿墙面滑开。若只按最近的 AABB 轴推出，
/// 倾斜墙面的切向位移就会丢失，z 坐标不再变化。
#[test]
fn character_slides_along_a_rotated_wall() {
    let mut world = World::new();
    let character = world.spawn((
        Transform::default(),
        Velocity {
            linear: [3.0, 0.0, 0.0],
        },
        CharacterController::default(),
    ));
    let (wall_transform, wall_body) = static_box([1.5, 1.0, 0.0], [0.5, 1.0, 0.5], yaw(20.0));
    world.spawn((wall_transform, wall_body));
    step_times(&mut world, 90);
    let transform = world.get::<Transform>(character).unwrap();
    assert!(
        transform.position[2].abs() > 0.3,
        "角色没有沿斜墙滑开：z={}",
        transform.position[2]
    );
}

/// `VelocitySystem` 必须**整份跳过**角色：角色的三轴位移全归 KCC 的角色阶段。
///
/// 若重复积分竖直速度，每帧位移就会累计两次 `vy·dt`。
/// 用非角色实体作对照，确保只有挂载 `physics.character` 的实体跳过三轴积分。
#[test]
fn velocity_system_leaves_characters_alone() {
    let mut world = World::new();
    let character = world.spawn((
        Transform::default(),
        Velocity {
            linear: [2.0, 3.0, 4.0],
        },
        CharacterController::default(),
    ));
    let plain = world.spawn((
        Transform::default(),
        Velocity {
            linear: [2.0, 3.0, 4.0],
        },
    ));
    let mut schedule = Schedule::new();
    schedule.add(VelocitySystem::default());
    schedule.run(&mut world, 0.5);
    let transform = world.get::<Transform>(character).unwrap();
    assert_eq!(
        transform.position,
        [0.0, 0.0, 0.0],
        "角色一个分量都不该被积分"
    );
    let plain_transform = world.get::<Transform>(plain).unwrap();
    assert!(
        (plain_transform.position[0] - 1.0).abs() < 1e-6
            && (plain_transform.position[1] - 1.5).abs() < 1e-6
            && (plain_transform.position[2] - 2.0).abs() < 1e-6,
        "非角色实体仍要三轴积分：{:?}",
        plain_transform.position
    );
}

/// 同一实体既有 `physics.body` 又有 `physics.character` 时只给一套托管：刚体优先。
#[test]
fn a_character_with_a_rigid_body_is_owned_by_the_body() {
    let mut world = World::new();
    let character = world.spawn((
        Transform::default(),
        Velocity {
            linear: [3.0, 0.0, 0.0],
        },
        CharacterController::default(),
        PhysicsBody {
            kind: "static".to_string(),
            shape: "cuboid".to_string(),
            half_extents: [0.5, 0.5, 0.5],
            ..PhysicsBody::default()
        },
    ));
    step_times(&mut world, 30);
    let transform = world.get::<Transform>(character).unwrap();
    assert_eq!(transform.position[0], 0.0);
    assert_eq!(transform.position[2], 0.0);
}

/// 同时挂 `physics.body` 与 `physics.character` 的实体由刚体表全权托管：
/// KCC 不给它建胶囊，`VelocitySystem` 也不碰它，位置只能由刚体表 / 脚本写。
///
/// 若角色阶段在刚体回写后又修改 `Transform`，下一帧刚体会再次覆盖位置，导致角色抖动。
#[test]
fn a_character_with_a_rigid_body_is_left_alone_by_the_character_systems() {
    let mut world = World::new();
    // ① 带刚体的角色不能被低箱的台阶判定抬高。
    world.spawn(static_box([0.0, -0.3, 0.0], [0.5, 0.5, 0.5], yaw(0.0)));
    let stepped = world.spawn((
        Transform::default(),
        Velocity::default(),
        CharacterController::default(),
        static_body([0.5, 0.5, 0.5]),
    ));
    // ② 带刚体的角色不能被 60° 陡坡的角色阻挡判定推出。
    world.spawn((Slope {
        origin: [10.0, 0.0, 0.0],
        size: [10.0, 10.0],
        rise: 17.32,
    },));
    let pushed = world.spawn((
        Transform {
            position: [12.0, 0.0, 0.0],
            ..Transform::default()
        },
        Velocity::default(),
        CharacterController::default(),
        static_body([0.5, 0.5, 0.5]),
    ));

    let mut schedule = Schedule::default_schedule(1);
    for _ in 0..30 {
        schedule.run(&mut world, FIXED_DT);
    }
    let stepped = world.get::<Transform>(stepped).unwrap();
    assert!(
        stepped.position[1].abs() < 1e-5,
        "带刚体的角色不该被台阶系统抬起来：y={}",
        stepped.position[1]
    );
    let pushed = world.get::<Transform>(pushed).unwrap();
    assert!(
        (pushed.position[0] - 12.0).abs() < 1e-4,
        "带刚体的角色不该被坡面系统推走：x={}",
        pushed.position[0]
    );
}

#[test]
fn a_character_at_rest_does_not_drift() {
    let mut world = World::new();
    let character = world.spawn((
        Transform::default(),
        Velocity::default(),
        CharacterController::default(),
    ));
    let (wall_transform, wall_body) = static_box([1.0, 1.0, 0.0], [0.5, 1.0, 0.5], yaw(0.0));
    world.spawn((wall_transform, wall_body));
    step_times(&mut world, 30);
    let transform = world.get::<Transform>(character).unwrap();
    // 竖直现在由胶囊中心反算回脚底（`y - center_height - rest_gap`），f32 往返会留
    // 一个最小可分辨量级的残差（实测 1.5e-8），不是漂移。
    assert!(
        transform.position.iter().all(|value| value.abs() < 1e-6),
        "静止角色不该漂移：{:?}",
        transform.position
    );
}

#[test]
fn character_motion_is_deterministic() {
    fn run() -> Vec<u32> {
        let mut world = World::new();
        let character = world.spawn((
            Transform::default(),
            Velocity {
                linear: [3.0, 0.0, 0.0],
            },
            CharacterController::default(),
        ));
        let (wall_transform, wall_body) = static_box([1.5, 1.0, 0.0], [0.5, 1.0, 0.5], yaw(45.0));
        world.spawn((wall_transform, wall_body));
        step_times(&mut world, 60);
        world
            .get::<Transform>(character)
            .unwrap()
            .position
            .iter()
            .map(|value| value.to_bits())
            .collect()
    }
    assert_eq!(run(), run());
}

/// 球形静态碰撞体同样需要阻挡角色移动。
#[test]
fn character_is_blocked_by_a_ball_collider() {
    let mut world = World::new();
    let character = world.spawn((
        Transform::default(),
        Velocity {
            linear: [6.0, 0.0, 0.0],
        },
        CharacterController::default(),
    ));
    world.spawn((
        Transform {
            position: [2.0, 1.0, 0.0],
            ..Transform::default()
        },
        PhysicsBody {
            kind: "static".to_string(),
            shape: "ball".to_string(),
            radius: 0.5,
            ..PhysicsBody::default()
        },
    ));
    step_times(&mut world, 60);
    let transform = world.get::<Transform>(character).unwrap();
    // 球心 x=2 / 半径 0.5 / 角色半径 0.3 → 胶囊中心停在 1.2 之前。
    assert!(
        transform.position[0] < 1.25,
        "角色穿过球体了：x={}",
        transform.position[0]
    );
    assert!(
        transform.position[0] > 0.8,
        "角色根本没走到球边：x={}",
        transform.position[0]
    );
    assert_eq!(world.get::<Velocity>(character).unwrap().linear[0], 0.0);
}

/// 默认调度下角色也不能一点点挤进陡坡：坡面现在有真碰撞体，KCC 直接挡住。
///
/// 这条用例每帧重新写一次速度来模拟"脚本每帧 `set_velocity`"的写法：撞墙那一帧
/// 速度会被回写成 0，脚本下一帧又写回去。逐帧断言脚底没有越过立面 —— 没有碰撞体时
/// KCC 只会按 `v·dt` 一直往前推，实测会一路穿到坡顶。
#[test]
fn a_character_does_not_creep_into_a_steep_slope_under_the_default_schedule() {
    let mut world = World::new();
    let character = world.spawn((
        Transform {
            position: [-2.0, 0.0, 0.0],
            ..Transform::default()
        },
        Velocity {
            linear: [3.0, 0.0, 0.0],
        },
        CharacterController::default(),
    ));
    world.spawn((Slope {
        origin: [0.0, 0.0, 0.0],
        size: [10.0, 10.0],
        rise: 17.32,
    },));
    let mut schedule = Schedule::default_schedule(1);
    for frame in 0..60 {
        // 模拟脚本每帧写一次速度（`set_velocity` 的行为）。
        if let Some(velocity) = world.get_mut::<Velocity>(character) {
            velocity.linear[0] = 3.0;
        }
        schedule.run(&mut world, FIXED_DT);
        let x = world.get::<Transform>(character).unwrap().position[0];
        assert!(x <= -0.1, "第 {frame} 帧脚底越过了陡坡立面：x={x}");
    }
    let transform = world.get::<Transform>(character).unwrap();
    // 坡面现在有真碰撞体：胶囊（半径 0.3、底面离地 rest_gap）先碰到 60° 斜面就停住，
    // 停位由"球心到斜面的距离 = 半径"决定，落在 x ≈ -0.16，而不是解析墙的 `-radius`。
    assert!(
        transform.position[0] > -0.4 && transform.position[0] < -0.1,
        "角色没停在陡坡斜面前：x={}",
        transform.position[0]
    );
    // 站在 y=0 的坡底，没被抬上坡面。
    assert!(transform.position[1].abs() < 1e-3);
}

/// 实体键换代（`Replace` / 组件增删 / 快照恢复）后角色必须继续被 KCC 驱动。
///
/// `xgc-world` 的 `replace_entity_raw` 会 `despawn + restore`，**实体 ID 不变、`EntityKey`
/// 换代**。角色托管表若只按 ID 做签名就会提前返回，`CharacterLink.key` 停在旧代际：
/// `World::get` 拒绝过期代际 → 水平位移静默冻结，旧胶囊还作为幽灵碰撞体留在 rapier 里。
#[test]
fn a_character_keeps_moving_after_its_entity_key_changes() {
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        Velocity {
            linear: [3.0, 0.0, 0.0],
        },
        CharacterController::default(),
    ));
    let id = world.entity(key).unwrap();
    // 全程同一个 `RapierPhysicsSystem`：换一个新的会把角色表整份重建，掩盖"签名没变"
    // 导致的过期句柄（这正是本用例要抓的东西）。
    let mut schedule = Schedule::new();
    schedule.add(VelocitySystem::default());
    schedule.add(RapierPhysicsSystem::default());
    for _ in 0..10 {
        schedule.run(&mut world, FIXED_DT);
    }
    let before = world.get::<Transform>(key).unwrap().position[0];
    assert!((before - 0.5).abs() < 1e-5, "x={before}");

    let data = world.entity_data(id).unwrap();
    let plan = world.plan(vec![Command::Replace { data }]);
    assert!(plan.is_valid(), "{:?}", plan.diagnostics);
    world.apply(&plan).unwrap();
    let replaced = world.key(id).unwrap();
    assert_ne!(replaced, key, "`Replace` 必须换代");

    for _ in 0..10 {
        schedule.run(&mut world, FIXED_DT);
    }
    let after = world.get::<Transform>(replaced).unwrap().position[0];
    assert!(
        (after - 1.0).abs() < 1e-5,
        "换代后角色水平位移被冻结：x={after}"
    );
}

/// 默认调度下角色必须能踏上 `0 < 台阶 <= snap_to_ground` 的低台阶。
///
/// 低台阶在贴地吸附范围内，若把刚抬起的角色又吸回地面，就永远爬不上台面。
/// 这里模拟 `character_simple_move` 每帧写入水平速度。KCC 撞到箱侧时会把水平速度
/// 回写为实际位移除以 dt，仅提交一次移动可能在撞墙后归零，无法覆盖连续上台阶的情形。
#[test]
fn character_steps_onto_a_low_box_under_the_default_schedule() {
    let mut world = World::new();
    let character = world.spawn((
        Transform {
            position: [-1.6, 0.0, 0.0],
            ..Transform::default()
        },
        Velocity {
            linear: [2.0, 0.0, 0.0],
        },
        CharacterController::default(),
    ));
    // 顶面 0.2 m 位于默认 `snap_to_ground` 范围内。
    let (box_transform, box_body) = static_box([0.0, 0.1, 0.0], [1.0, 0.1, 1.0], yaw(0.0));
    world.spawn((box_transform, box_body));
    let mut schedule = Schedule::default_schedule(1);
    for _ in 0..45 {
        if let Some(velocity) = world.get_mut::<Velocity>(character) {
            velocity.linear = [2.0, 0.0, 0.0];
        }
        schedule.run(&mut world, FIXED_DT);
    }
    let transform = *world.get::<Transform>(character).unwrap();
    assert!(
        transform.position[0] > -1.0,
        "角色没走上台阶：x={}",
        transform.position[0]
    );
    assert!(
        (transform.position[1] - 0.2).abs() < 1e-3,
        "默认调度下角色必须站在 0.2 m 台阶上：y={}",
        transform.position[1]
    );
}

/// 小半径胶囊也要能上台阶：KCC 会停在距立面 `offset = skin_width` 处
/// （`check_and_fix_penetrations` 是空实现，必须留间隙），台阶判据要按这份间隙外扩。
/// 不外扩时 0.3 半径能靠"胶囊肚皮比台阶顶宽"的巧合多吃进一点，0.05 半径就永远够不到
/// 台阶面：撞住后 KCC 把速度回写成 0（净位移被 nudge 抵消），预测位移也归零 → 一次都抬不起来。
#[test]
fn a_small_capsule_still_steps_onto_a_low_box() {
    let mut world = World::new();
    let character = world.spawn((
        Transform {
            position: [-1.6, 0.0, 0.0],
            ..Transform::default()
        },
        Velocity {
            linear: [1.0, 0.0, 0.0],
        },
        CharacterController {
            radius: 0.05,
            ..CharacterController::default()
        },
    ));
    let (box_transform, box_body) = static_box([0.0, 0.1, 0.0], [1.0, 0.1, 1.0], yaw(0.0));
    world.spawn((box_transform, box_body));
    let mut schedule = Schedule::default_schedule(1);
    for _ in 0..90 {
        if let Some(velocity) = world.get_mut::<Velocity>(character) {
            velocity.linear = [1.0, 0.0, 0.0];
        }
        schedule.run(&mut world, FIXED_DT);
    }
    let transform = *world.get::<Transform>(character).unwrap();
    assert!(
        transform.position[0] > -1.0,
        "小半径角色没走上台阶：x={}",
        transform.position[0]
    );
    assert!(
        (transform.position[1] - 0.2).abs() < 1e-3,
        "小半径角色必须站在 0.2 m 台阶上：y={}",
        transform.position[1]
    );
}

/// 顶着墙起跳：接触法线是**普通竖直墙**（`n.y ≈ 0` 也小于 `cos(slope_limit)`），陡坡当墙规则
/// 必须只在"起点着地且没有向上意图"时生效，否则起跳帧的竖直位移会被清零、`grounded` 又写回
/// true —— 角色原地空跳、松开墙才突然弹起。
#[test]
fn a_character_jumps_while_pressed_against_a_wall() {
    let mut world = World::new();
    let character = world.spawn((
        Transform::default(),
        Velocity {
            linear: [3.0, 5.0, 0.0],
        },
        CharacterController::default(),
    ));
    // 墙在 x = 0.5 处（半宽 0.5、中心 x = 1.0），角色贴上去后仍要继续朝墙推。
    let (wall_transform, wall_body) = static_box([1.0, 1.0, 0.0], [0.5, 1.0, 2.0], yaw(0.0));
    world.spawn((wall_transform, wall_body));

    let mut peak = 0.0_f32;
    // 起跳后约 61 帧（vy=5、g=9.81）才落回地面，留到 90 帧确认真的落地。
    for _ in 0..90 {
        if let Some(velocity) = world.get_mut::<Velocity>(character) {
            velocity.linear[0] = 3.0;
        }
        step_times(&mut world, 1);
        let y = world.get::<Transform>(character).unwrap().position[1];
        peak = peak.max(y);
    }
    let transform = *world.get::<Transform>(character).unwrap();
    assert!(
        peak > 0.5,
        "顶着墙也必须正常起跳（竖直位移不该被陡坡当墙规则清零）：峰值 y={peak}"
    );
    assert!(
        transform.position[1].abs() < 1e-2,
        "起跳后必须落回地面：y={}",
        transform.position[1]
    );
}

/// 贴着墙下落：起点不在地面，陡坡当墙规则不得接管竖直位移，否则角色挂在墙上、
/// `vy` 每帧累加，松手时整段位移一次性放行。
#[test]
fn a_falling_character_keeps_falling_while_pressed_against_a_wall() {
    let mut world = World::new();
    let character = world.spawn((
        Transform {
            position: [0.0, 3.0, 0.0],
            ..Transform::default()
        },
        Velocity {
            linear: [3.0, 0.0, 0.0],
        },
        CharacterController::default(),
    ));
    // 墙要高到能盖住起点（y = 3），否则"挂在墙上"根本不会发生。
    let (wall_transform, wall_body) = static_box([1.0, 3.0, 0.0], [0.5, 3.0, 2.0], yaw(0.0));
    world.spawn((wall_transform, wall_body));

    for _ in 0..180 {
        if let Some(velocity) = world.get_mut::<Velocity>(character) {
            velocity.linear[0] = 3.0;
        }
        step_times(&mut world, 1);
    }
    let transform = *world.get::<Transform>(character).unwrap();
    assert!(
        transform.position[1].abs() < 1e-2,
        "贴着墙也必须正常落地（不该挂在墙上）：y={}",
        transform.position[1]
    );
}
