//! S2 只读诊断：把 25k 体（5000 动态盒 + 20000 静态体）的固定步成本拆开量。
//!
//! 回答两个问题：
//! 1) `physics_yard_mid` 的 ~27.5ms 里，Rapier 的 broad-phase / narrow-phase+solver /
//!    query 树 refit / 以及 XGC 自己的包装层各占多少；
//! 2) 预热后接触对与活跃体/休眠体的数量，用来判断优化方向（而不是凭感觉改）。
//!
//! 这是只读诊断：不改默认调度、不改 Rapier 配置，也不参与验收。运行：
//!   RUST_TEST_THREADS=1 cargo test -p xgc-sim --release --test s2_diag -- --ignored --nocapture --test-threads=1

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rapier3d::na::Isometry3;
use rapier3d::prelude::*;

const FIXED_DT: f32 = 1.0 / 60.0;
const DYNAMIC_BODIES: usize = 5000;
const COLUMNS: usize = 100;
const WARMUP_STEPS: usize = 18;
const SAMPLES: usize = 12;

fn iso(pos: [f32; 3]) -> Isometry3<f32> {
    Isometry3::translation(pos[0], pos[1], pos[2])
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[derive(Default)]
struct EventCounter {
    collisions: AtomicU64,
}

struct CountingEvents {
    counter: Arc<EventCounter>,
}

impl EventHandler for CountingEvents {
    fn handle_collision_event(
        &self,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        _event: CollisionEvent,
        _contact_pair: Option<&ContactPair>,
    ) {
        self.counter.collisions.fetch_add(1, Ordering::Relaxed);
    }

    fn handle_contact_force_event(
        &self,
        _dt: Real,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        _contact_pair: &ContactPair,
        _total_force_magnitude: Real,
    ) {
    }
}

/// 自定义 broad-phase：一个 pair 都不发出，用来隔离「窄相 + 求解器 + 积分 + query」的固定成本。
struct NoPairBroadPhase;

impl BroadPhase for NoPairBroadPhase {
    fn update(
        &mut self,
        _dt: Real,
        _prediction_distance: Real,
        _colliders: &mut ColliderSet,
        _bodies: &RigidBodySet,
        _modified_colliders: &[ColliderHandle],
        _removed_colliders: &[ColliderHandle],
        events: &mut Vec<BroadPhasePairEvent>,
    ) {
        events.clear();
    }
}

/// 包一层计时，记录 pipeline 内部 broad-phase 的纯耗时（不改语义）。
struct TimedBroadPhase<B: BroadPhase> {
    inner: B,
    total: Duration,
    calls: u64,
}

impl<B: BroadPhase> TimedBroadPhase<B> {
    fn new(inner: B) -> Self {
        Self {
            inner,
            total: Duration::ZERO,
            calls: 0,
        }
    }
}

impl<B: BroadPhase> BroadPhase for TimedBroadPhase<B> {
    fn update(
        &mut self,
        dt: Real,
        prediction_distance: Real,
        colliders: &mut ColliderSet,
        bodies: &RigidBodySet,
        modified_colliders: &[ColliderHandle],
        removed_colliders: &[ColliderHandle],
        events: &mut Vec<BroadPhasePairEvent>,
    ) {
        let started = Instant::now();
        self.inner.update(
            dt,
            prediction_distance,
            colliders,
            bodies,
            modified_colliders,
            removed_colliders,
            events,
        );
        self.total += started.elapsed();
        self.calls += 1;
    }
}

struct RawState {
    bodies: RigidBodySet,
    colliders: ColliderSet,
    islands: IslandManager,
    narrow_phase: NarrowPhase,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    ccd_solver: CCDSolver,
    pipeline: PhysicsPipeline,
    query: QueryPipeline,
    integration: IntegrationParameters,
    gravity: Vector<Real>,
    dynamic: Vec<RigidBodyHandle>,
}

/// 与 `physics_yard.rs::yard` 同布局、同插入顺序（固定体 ID 与碰撞体顺序会影响 broad-phase 行为，
/// 所以这里刻意逐条照抄，而不是随便摆 25k 个盒子）。
fn build_state() -> RawState {
    let mut bodies = RigidBodySet::new();
    let mut colliders = ColliderSet::new();
    let mut dynamic = Vec::with_capacity(DYNAMIC_BODIES);
    for index in 0..DYNAMIC_BODIES {
        let x = (index % COLUMNS) as f32 * 3.0;
        let z = (index / COLUMNS) as f32 * 3.0;
        add_fixed(
            &mut bodies,
            &mut colliders,
            [x, -0.25, z],
            [1.25, 0.25, 1.25],
        );
        for [dx, dz] in [[-1.0, -1.0], [-1.0, 1.0], [1.0, -1.0]] {
            add_fixed(
                &mut bodies,
                &mut colliders,
                [x + dx, 0.4, z + dz],
                [0.2, 0.4, 0.2],
            );
        }
        let position = [x, 0.63 + (index % 7) as f32 * 0.013, z];
        dynamic.push(add_dynamic(&mut bodies, &mut colliders, position));
    }

    let mut query = QueryPipeline::new();
    query.update(&colliders);
    let integration = IntegrationParameters {
        dt: FIXED_DT,
        ..Default::default()
    };

    RawState {
        bodies,
        colliders,
        islands: IslandManager::new(),
        narrow_phase: NarrowPhase::new(),
        impulse_joints: ImpulseJointSet::new(),
        multibody_joints: MultibodyJointSet::new(),
        ccd_solver: CCDSolver::new(),
        pipeline: PhysicsPipeline::new(),
        query,
        integration,
        gravity: vector![0.0, -9.81, 0.0],
        dynamic,
    }
}

fn body_builder(kind: &str, pos: [f32; 3]) -> RigidBodyBuilder {
    // 与 `rapier_world/bodies.rs::build_body` 保持同一组参数：默认 friction 0.5、restitution 0、
    // density 1.0、angular_damping 0.05、linear_damping 0、can_sleep(true)、静态体 gravity_scale 0。
    let base = match kind {
        "fixed" => RigidBodyBuilder::fixed().gravity_scale(0.0),
        _ => RigidBodyBuilder::dynamic().gravity_scale(1.0),
    };
    base.position(iso(pos))
        .linear_damping(0.0)
        .angular_damping(0.05)
        .can_sleep(true)
}

fn collider_builder(half: [f32; 3]) -> ColliderBuilder {
    ColliderBuilder::cuboid(half[0], half[1], half[2])
        .friction(0.5)
        .restitution(0.0)
        .sensor(false)
        .density(1.0)
        .active_events(ActiveEvents::COLLISION_EVENTS)
}

fn add_fixed(
    bodies: &mut RigidBodySet,
    colliders: &mut ColliderSet,
    pos: [f32; 3],
    half: [f32; 3],
) {
    let handle = bodies.insert(body_builder("fixed", pos));
    colliders.insert_with_parent(collider_builder(half), handle, bodies);
}

fn add_dynamic(
    bodies: &mut RigidBodySet,
    colliders: &mut ColliderSet,
    pos: [f32; 3],
) -> RigidBodyHandle {
    let handle = bodies.insert(body_builder("dynamic", pos));
    colliders.insert_with_parent(collider_builder([0.5, 0.5, 0.5]), handle, bodies);
    handle
}

fn percentile(sorted: &[f64], p: usize) -> f64 {
    sorted[(sorted.len() * p).div_ceil(100) - 1]
}

fn run_variant<B: BroadPhase>(label: &str, mut broad_phase: B, query_enabled: bool) -> B {
    let mut state = build_state();
    let counter = Arc::new(EventCounter::default());
    let events = CountingEvents {
        counter: Arc::clone(&counter),
    };

    let step = |state: &mut RawState, broad_phase: &mut B| {
        state.pipeline.step(
            &state.gravity,
            &state.integration,
            &mut state.islands,
            broad_phase,
            &mut state.narrow_phase,
            &mut state.bodies,
            &mut state.colliders,
            &mut state.impulse_joints,
            &mut state.multibody_joints,
            &mut state.ccd_solver,
            if query_enabled {
                Some(&mut state.query)
            } else {
                None
            },
            &(),
            &events,
        );
    };

    let warmup_started = Instant::now();
    for _ in 0..WARMUP_STEPS {
        step(&mut state, &mut broad_phase);
    }
    let warmup = warmup_started.elapsed();

    let events_before = counter.collisions.load(Ordering::Relaxed);
    let mut times = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        step(&mut state, &mut broad_phase);
        times.push(ms(started.elapsed()));
    }
    let events_during = counter.collisions.load(Ordering::Relaxed) - events_before;

    let mut sorted = times.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let per_step = times
        .iter()
        .map(|value| format!("{value:.1}"))
        .collect::<Vec<_>>()
        .join(",");
    let sleeping = state
        .bodies
        .iter()
        .filter(|(_, body)| body.is_sleeping())
        .count();
    let ys: Vec<f32> = state
        .dynamic
        .iter()
        .map(|handle| state.bodies[*handle].translation().y)
        .collect();
    let min_y = ys.iter().copied().fold(f32::INFINITY, f32::min);
    let max_y = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let counters = &state.pipeline.counters;

    eprintln!(
        "== {label} ==\n  warmup(18)={:.1}ms avg={:.2}ms | samples={SAMPLES} p50={:.2}ms p95={:.2}ms min={:.2}ms mean={:.2}ms\n  per_step_ms=[{per_step}]\n  counters: enabled={} contact_pairs={} contacts={} constraints={} ccd_substeps={}\n  bodies: sleeping={sleeping} active_dynamic={} dynamic_y=[{min_y:.4},{max_y:.4}] first_box_y={:.4}\n  events: during_warmup={events_before} during_samples={events_during} (per step={:.1})",
        ms(warmup),
        ms(warmup) / WARMUP_STEPS as f64,
        percentile(&sorted, 50),
        percentile(&sorted, 95),
        sorted[0],
        mean,
        counters.enabled,
        counters.cd.ncontact_pairs,
        counters.solver.ncontacts,
        counters.solver.nconstraints,
        counters.ccd.num_substeps,
        state.islands.active_dynamic_bodies().len(),
        ys[0],
        events_during as f64 / SAMPLES as f64,
    );
    broad_phase
}

#[test]
#[ignore = "需要 Release；S2 只读诊断（约 10-20 秒）"]
fn s2_mid_pipeline_breakdown() {
    eprintln!(
        "S2 diag: dynamic={DYNAMIC_BODIES} static={} dt={FIXED_DT}",
        DYNAMIC_BODIES * 4
    );

    // 1) 与默认调度同款：QueryPipeline 在线 + 碰撞事件（Rapier 实际跑的就是这个）。
    let bp = run_variant(
        "full: DefaultBroadPhase + query=Some + events",
        TimedBroadPhase::new(DefaultBroadPhase::new()),
        true,
    );
    eprintln!(
        "  broad_phase 内部耗时: calls={} total={:.1}ms avg={:.2}ms/step",
        bp.calls,
        ms(bp.total),
        ms(bp.total) / bp.calls.max(1) as f64
    );

    // 2) 只去掉 query 更新（broad-phase/窄相/求解器不变）→ full - noquery = query 树成本。
    run_variant(
        "no query: DefaultBroadPhase + query=None + events",
        TimedBroadPhase::new(DefaultBroadPhase::new()),
        false,
    );

    // 3) broad-phase 不产出任何 pair + 无 query → 只剩管线固定成本（积分/岛/solver 空跑/事件）。
    run_variant(
        "no pairs + no query: NoPairBroadPhase + query=None",
        NoPairBroadPhase,
        false,
    );

    // 4) broad-phase 不产出 pair、但保留 query → 隔离 query 在「无活跃接触」时的成本。
    run_variant(
        "no pairs + query: NoPairBroadPhase + query=Some",
        NoPairBroadPhase,
        true,
    );
}
