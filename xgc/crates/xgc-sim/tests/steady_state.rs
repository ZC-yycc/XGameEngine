//! 热路径门禁：稳态帧的堆分配次数与帧耗时。
//!
//! 为什么要有它：`World::update` 级别的每帧分配会让 GC 压力与帧时间抖动都跟着
//! 实体数线性涨；这类回归在功能测试里完全看不见，只能靠计数分配器钉住。
//! 判据分两半：
//! - 分配次数是**硬门禁**（计数分配器 + 线程本地计数器：每个测试线程只看自己
//!   的分配，不依赖机器速度，也不会被并行跑的其他用例污染）；
//! - 帧耗时只**打印**，不设阈值（CI 机器与开发机差异太大，写死阈值等于给机器
//!   调验收线）。想拿稳态数字时用 `--release --ignored` 跑 `steady_state_throughput`。
//!
//! 计数器必须按线程隔离：libtest 在独立工作线程跑用例。进程全局计数在 release
//! 下会误记其它线程的收尾分配，实测并行量测 20/20 假红。

mod support;

use std::time::Instant;

use support::{reset_counter, snapshot};
use xgc_sim::Simulation;
use xgc_world::{Name, PhysicsBody, Transform, Velocity, World};

/// 与演示世界同量级的稳态负载：200 个带速度的实体 + 10 个动态刚体。
///
/// 刻意不用证据世界（`showcase-particles.json`）：那份世界是场景资产，改资产
/// 就改门禁判据；这里用代码构造，判据只随引擎代码动。
fn demo_world() -> World {
    let mut world = World::new();
    for index in 0..200 {
        world.spawn((
            Transform {
                position: [index as f32 * 0.5, 0.0, 0.0],
                ..Transform::default()
            },
            Velocity::default(),
            Name {
                value: format!("walker_{index}"),
            },
        ));
    }
    for index in 0..10 {
        world.spawn((
            Transform {
                position: [index as f32, 5.0, 0.0],
                ..Transform::default()
            },
            PhysicsBody::default(),
        ));
    }
    world
}

/// 预热：第一帧要建刚体表 / 申请临时缓冲，那些钱不该记到稳态账上。
fn warmed() -> Simulation {
    let mut simulation = Simulation::new(demo_world());
    for _ in 0..8 {
        simulation.step(Vec::new()).expect("预热帧必须成功");
    }
    simulation
}

fn measure_frames(simulation: &mut Simulation, frames: u64) {
    for _ in 0..frames {
        simulation.step(Vec::new()).expect("稳态帧必须成功");
    }
}

#[test]
fn steady_state_frames_stay_within_the_allocation_budget() {
    let mut simulation = warmed();
    // 预热之后才清零：预热帧的分配不属于稳态账。
    reset_counter();
    measure_frames(&mut simulation, 60);
    let (allocations, bytes) = snapshot().expect("量测线程的计数器");
    eprintln!(
        "steady-state: 60 帧 {allocations} 次分配 / {bytes} 字节，实体 {}",
        simulation.world().len()
    );
    // 固定场景实测 434 次 / 37,744 B（约 7.23 次/帧）：全部来自 rapier 自身
    // （稳态 6 次/帧 + 第 58/64 帧宽相区域预热 74 次），XGC 层为 0（精确归因见
    // `steady_state_allocations_are_exactly_rapier_residual`）；预算保持 720 不抬线。
    let budget = 60 * 12;
    assert!(
        allocations <= budget,
        "稳态帧分配超预算：60 帧分配了 {allocations} 次（{bytes} 字节），预算 {budget} 次"
    );
}

/// 严格归因门禁：`step` / `advance_with` 稳态 60 帧的分配必须**精确等于**
/// rapier 自身残量——XGC 自有层（trace 记录、世界计划/事件、回写）必须为 0。
///
/// 为什么是 434 次 / 37,744 B（逐次抓栈证据见 `tmp/xgc-m2-s1/t15-trace2.log`）：
/// - 360 次 / 26,880 B = rapier `PhysicsPipeline::step` 每帧 6 次局部 Vec：
///   3 次 `NarrowPhase::select_active_contacts`（`manifolds`：32/64/128 B）加
///   3 次 `RigidBodyColliders::update_positions`（`modified_colliders`：
///   32/64/128 B）。两者都在 `step` 内部 `Vec::new()` 后丢弃容量，rapier 没有
///   公开钩子可注入复用缓冲，XGC 层消除不了（不 patch/vendor 上游）。
/// - 74 次 / 10,864 B = 10 个动态盒在第 58/64 帧下落到 y≈0.4/−0.6 时穿过
///   rapier Multi-SAP 宽相区域边界，触发区域/代理创建（`SAPRegion`、`SAPProxies`、
///   `SAPAxis` 等）；属一次性区域结构预热，之后区域被回收池复用，不再增长。
/// - 原 438 次中另有 4 次 / 7,680 B 来自 `Trace.frames` 空 Vec 扩容；首次写入时
///   预留 1024 帧（32 KiB）后归零，`step` 与 `advance_with` 剩余分配因此相同。
///
/// 为什么钉精确值而不是只设上限：上限 720 区分不出「rapier 残量」与「XGC 层回归」；
/// 钉死后，任何自有层新增分配或 rapier 稳态行为变化都会红，迫使更新归因。
#[test]
fn steady_state_allocations_are_exactly_rapier_residual() {
    // 纯速度实体（无刚体）：XGC 自有层走完整 `step`（世界计划/调度/回写/trace）
    // 必须严格 0 分配，同时证明 trace 预留对 60 帧回放足够。
    let mut world = World::new();
    for index in 0..200 {
        world.spawn((
            Transform {
                position: [index as f32 * 0.5, 0.0, 0.0],
                ..Transform::default()
            },
            Velocity::default(),
            Name {
                value: format!("walker_{index}"),
            },
        ));
    }
    let mut pure = Simulation::new(world);
    for _ in 0..8 {
        pure.step(Vec::new()).expect("预热帧必须成功");
    }
    reset_counter();
    measure_frames(&mut pure, 60);
    assert_eq!(
        snapshot().expect("量测线程的计数器"),
        (0, 0),
        "无刚体世界的整帧稳态必须零分配（XGC 自有层含 trace 预留）"
    );
    assert_eq!(
        pure.trace().frames.len(),
        68,
        "60 帧回放应记录 68 条（预热 8 + 测量 60）"
    );

    // 完整世界 + `advance_with`（宿主/固定步路径，不写 trace）：精确等于 rapier 残量。
    let mut simulation = Simulation::new(demo_world());
    for _ in 0..8 {
        simulation
            .advance_with(Vec::new(), |_| {})
            .expect("预热帧必须成功");
    }
    reset_counter();
    for _ in 0..60 {
        simulation
            .advance_with(Vec::new(), |_| {})
            .expect("稳态帧必须成功");
    }
    let (advance_allocations, advance_bytes) = snapshot().expect("量测线程的计数器");
    assert_eq!(
        (advance_allocations, advance_bytes),
        (434, 37_744),
        "advance_with 稳态 60 帧应精确等于 rapier 残量（360 稳态 + 74 宽相预热）"
    );
    assert!(
        simulation.trace().frames.is_empty(),
        "advance_with 不应写回放记录"
    );
    assert_eq!(
        simulation.trace().frames.capacity(),
        0,
        "不记录 trace 的宿主不应分配回放缓冲"
    );

    // 完整世界 + `step`（写 trace，已预留）：与 advance_with 相同，证明 trace 0 分配。
    let mut simulation = warmed();
    reset_counter();
    measure_frames(&mut simulation, 60);
    let (step_allocations, step_bytes) = snapshot().expect("量测线程的计数器");
    assert_eq!(
        (step_allocations, step_bytes),
        (434, 37_744),
        "step 稳态 60 帧应精确等于 rapier 残量；trace 预留后不再多出 4 次 / 7,680 B"
    );
    assert_eq!(simulation.trace().frames.len(), 68);
}

#[test]
fn foundation_world_loop_has_no_allocations() {
    use xgc_world::{GlobalTransform, Parent};

    const ENTITIES: usize = 256;
    const WARMUP: u64 = 8;
    const FRAMES: u64 = 60;
    const SAMPLES: usize = 9;
    let mut world = World::new();
    let root = world.spawn((
        Transform::default(),
        Velocity {
            linear: [60.0, 0.0, 0.0],
        },
        GlobalTransform::default(),
    ));
    let parent = world.entity(root).unwrap();
    let mut last_child = root;
    for _ in 1..ENTITIES {
        last_child = world.spawn((
            Transform {
                position: [1.0, 0.0, 0.0],
                ..Transform::default()
            },
            Parent { entity: parent },
            GlobalTransform::default(),
        ));
    }
    let mut simulation = Simulation::new(world);
    assert_eq!(simulation.parallel_threads(), 1);
    assert_eq!(simulation.world().len(), ENTITIES);
    // 宿主和固定步共用 advance_with；基础循环不累计回放记录。
    let mut step = |expected_frame| {
        let frame = simulation.advance_with(Vec::new(), |_| {}).unwrap();
        assert_eq!(frame, expected_frame);
    };
    for frame in 0..WARMUP {
        step(frame);
    }

    let mut samples = [(0, 0); SAMPLES];
    for (sample, counts) in samples.iter_mut().enumerate() {
        reset_counter();
        let first_frame = WARMUP + (sample as u64) * FRAMES;
        for frame in first_frame..(first_frame + FRAMES) {
            step(frame);
        }
        *counts = snapshot().expect("量测线程的计数器");
    }
    let frames = WARMUP + (SAMPLES as u64) * FRAMES;
    let world = simulation.world();
    let child = world.get::<GlobalTransform>(last_child).unwrap();
    assert_eq!(world.len(), ENTITIES);
    assert_eq!(child.position, [frames as f32 + 1.0, 0.0, 0.0]);
    assert!(simulation.trace().frames.is_empty());

    let mut calls = samples.map(|(calls, _)| calls);
    let mut bytes = samples.map(|(_, bytes)| bytes);
    calls.sort_unstable();
    bytes.sort_unstable();
    eprintln!(
        "M0 foundation_world entities={ENTITIES} warmup={WARMUP} frames_per_sample={FRAMES} child_x={} calls_median={} calls_range={}..{} bytes_median={} bytes_range={}..{} samples={samples:?}",
        child.position[0],
        calls[SAMPLES / 2],
        calls[0],
        calls[SAMPLES - 1],
        bytes[SAMPLES / 2],
        bytes[0],
        bytes[SAMPLES - 1],
    );
    assert_eq!(samples, [(0, 0); SAMPLES], "基础世界预热后应零分配");
}

#[test]
fn hashing_numeric_and_string_fields_does_not_allocate() {
    let world = demo_world();
    const EXPECTED_HASH: u64 = 0xcda5_ee4b_28a9_f49e;
    assert_eq!(world.state_hash(), EXPECTED_HASH);
    reset_counter();
    let mut hash = 0u64;
    for _ in 0..60 {
        hash = hash.wrapping_add(std::hint::black_box(&world).state_hash());
    }
    let (allocations, _) = snapshot().expect("量测线程的计数器");
    assert_eq!(hash, EXPECTED_HASH.wrapping_mul(60));
    assert_eq!(
        allocations, 0,
        "含名字和刚体的世界哈希必须零分配：60 次共分配 {allocations} 次"
    );
}

#[test]
fn hashing_many_entities_reuses_the_sort_buffer() {
    let mut world = World::new();
    let removed: Vec<_> = (0..5_000)
        .map(|_| world.spawn((Transform::default(),)))
        .collect();
    for _ in 0..5_000 {
        world.spawn((Transform::default(),));
    }
    for key in removed {
        assert!(world.despawn(key));
    }
    // 复用句柄槽会让实体 ID 的遍历顺序与排序后的顺序不同。
    for _ in 0..5_000 {
        world.spawn((Transform::default(),));
    }
    let expected = world.state_hash();
    reset_counter();
    let actual = std::hint::black_box(&world).state_hash();
    let (allocations, _) = snapshot().expect("量测线程的计数器");
    assert_eq!(actual, expected);
    assert_eq!(allocations, 0, "大世界哈希的排序不能分配临时缓冲");
}

#[test]
fn kinematic_parent_chain_reuses_working_storage() {
    use xgc_sim::{RapierWorld, FIXED_DT};
    use xgc_world::Parent;

    let mut world = World::new();
    let root = world.spawn((Transform::default(),));
    let mut parent = world.entity(root).unwrap();
    // 八层链会超过临时 Vec 首次分配的容量，覆盖扩容后的复用。
    for _ in 0..6 {
        let node = world.spawn((Transform::default(), Parent { entity: parent }));
        parent = world.entity(node).unwrap();
    }
    world.spawn((
        Transform::default(),
        Parent { entity: parent },
        PhysicsBody {
            kind: "kinematic".into(),
            ..PhysicsBody::default()
        },
    ));

    let mut physics = RapierWorld::new();
    let mut step = |frame| {
        let y = 2.0 + (frame % 4) as f32 * 0.5;
        world.get_mut::<Transform>(root).unwrap().position[1] = y;
        physics.step(&mut world, FIXED_DT);
        // 每一步都从碰撞世界读父节点的新位置，避免建体后跳过同步时假绿。
        assert_eq!(physics.ground_under(0.0, 0.0, 16.0), Some(y + 0.5));
    };
    for frame in 0..8 {
        step(frame);
    }

    reset_counter();
    for frame in 8..68 {
        step(frame);
    }
    let (allocations, bytes) = snapshot().expect("量测线程的计数器");
    eprintln!("kinematic parent chain: 60 帧 {allocations} 次分配 / {bytes} 字节");
    assert_eq!(physics.rebuild_count(), 1);
    assert_eq!(physics.body_patch_count(), 0);
    // 为固定负载保留 Rapier 单步的分配预算；父链扩容只需在预热阶段发生。
    assert!(
        allocations <= 60 * 3,
        "运动学刚体父链超预算：60 帧 {allocations} 次分配 / {bytes} 字节"
    );
}

#[test]
fn ui_layout_reuses_working_storage() {
    use xgc_sim::{System, UiLayoutSystem, FIXED_DT};
    use xgc_world::{Parent, UiElement, UiLayout};

    let mut world = World::new();
    let hud = world.spawn((
        UiElement {
            anchor_min: [0.5, 0.0],
            anchor_max: [0.5, 0.0],
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let hud_id = world.entity(hud).unwrap();
    let panel = world.spawn((
        Parent { entity: hud_id },
        UiElement {
            offset_min: [32.0, 16.0],
            offset_max: [416.0, 144.0],
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let panel_id = world.entity(panel).unwrap();
    // 让 HUD 的元素数超过标准库稳定排序的栈缓冲，覆盖大型布局的稳态开销。
    let tile = (0..1024)
        .map(|index| {
            let x = (index % 32) as f32 * 12.0;
            let y = (index / 32) as f32 * 4.0;
            world.spawn((
                Parent { entity: panel_id },
                UiElement {
                    offset_min: [x, y],
                    offset_max: [x + 8.0, y + 8.0],
                    ..UiElement::default()
                },
                UiLayout::default(),
            ))
        })
        .last()
        .unwrap();

    let mut system = UiLayoutSystem::default();
    let mut step = |frame: u32| {
        let slide = (frame % 8) as f32 * 4.0;
        let visible = frame % 2 == 0;
        let element = world.get_mut::<UiElement>(hud).unwrap();
        element.offset_min = [slide, 0.0];
        element.offset_max = [slide + 320.0, 240.0];
        element.visible = visible;
        system.run(&mut world, FIXED_DT);
        // 末端元素随 HUD 移动，并落在两级裁剪后的矩形之外。
        let hud_left = 640.0 + slide;
        let layout = world.get::<UiLayout>(tile).unwrap();
        assert_eq!(layout.rect, [hud_left + 404.0, 140.0, 8.0, 8.0]);
        assert_eq!(layout.clip, [hud_left + 32.0, 16.0, 288.0, 128.0]);
        assert_eq!(layout.visible, visible);
    };
    for frame in 0..8 {
        step(frame);
    }

    let start = Instant::now();
    reset_counter();
    for frame in 8..68 {
        step(frame);
    }
    let (allocations, bytes) = snapshot().expect("量测线程的计数器");
    eprintln!(
        "UI layout: 60 帧 / {} 个元素 / {allocations} 次分配 / {bytes} 字节 / {:?}",
        world.len(),
        start.elapsed()
    );
    assert_eq!(allocations, 0, "UI 布局稳态不应分配：{bytes} 字节");
}

#[test]
fn ui_layout_reuses_buffers_across_worlds() {
    use xgc_sim::{System, UiLayoutSystem, FIXED_DT};
    use xgc_world::{Parent, UiElement, UiLayout};

    let mut world = World::new();
    let spare = world.spawn((Parent::default(), UiElement::default(), UiLayout::default()));
    let first = world.spawn((
        Parent::default(),
        UiElement {
            offset_min: [10.0, 0.0],
            offset_max: [50.0, 40.0],
            visible: false,
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let first_id = world.entity(first).unwrap();
    let second = world.spawn((
        Parent { entity: first_id },
        UiElement {
            offset_min: [20.0, 0.0],
            offset_max: [80.0, 50.0],
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    world.get_mut::<Parent>(first).unwrap().entity = world.entity(second).unwrap();
    // swap_remove 将较大的 ID 挪到首行，循环仍应从较小的 ID 开始求解。
    assert!(world.despawn(spare));
    UiLayoutSystem {
        viewport: [200.0, 100.0],
    }
    .run(&mut world, FIXED_DT);
    let first_layout = world.get::<UiLayout>(first).unwrap();
    assert_eq!(first_layout.rect, [30.0, 0.0, 40.0, 40.0]);
    assert_eq!(first_layout.clip, [20.0, 0.0, 60.0, 50.0]);
    assert!(!first_layout.visible);
    let second_layout = world.get::<UiLayout>(second).unwrap();
    assert_eq!(second_layout.rect, [20.0, 0.0, 60.0, 50.0]);
    assert_eq!(second_layout.clip, [0.0, 0.0, 200.0, 100.0]);
    assert!(second_layout.visible);

    let mut other = World::new();
    let child = other.spawn((
        Parent { entity: first_id },
        UiElement {
            anchor_min: [1.0, 0.0],
            anchor_max: [1.0, 0.0],
            offset_min: [-45.0, 10.0],
            offset_max: [-25.0, 20.0],
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    reset_counter();
    UiLayoutSystem {
        viewport: [300.0, 200.0],
    }
    .run(&mut other, FIXED_DT);
    let (allocations, _) = snapshot().expect("量测线程的计数器");
    assert_eq!(allocations, 0, "同一线程换世界后应继续复用布局缓冲");
    // 第二个世界缺少该父节点，必须按自己的视口求解。
    let layout = other.get::<UiLayout>(child).unwrap();
    assert_eq!(layout.rect, [255.0, 10.0, 20.0, 10.0]);
    assert_eq!(layout.clip, [0.0, 0.0, 300.0, 200.0]);
    assert!(layout.visible);
}

/// 默认忽略：帧耗时只在 `--release` 下有意义。
#[test]
#[ignore = "计时只在 release 下有意义：cargo test -p xgc-sim --release --test steady_state -- --ignored --nocapture"]
fn steady_state_throughput() {
    let mut simulation = warmed();
    let frames = 600;
    let start = Instant::now();
    measure_frames(&mut simulation, frames);
    let elapsed = start.elapsed();
    let per_frame = elapsed.as_secs_f64() / frames as f64;
    eprintln!(
        "throughput: {frames} 帧 {:?}，{:.3} ms/帧，实体 {}",
        elapsed,
        per_frame * 1000.0,
        simulation.world().len()
    );
    assert!(per_frame > 0.0 && per_frame.is_finite(), "帧耗时必须有限");
}
