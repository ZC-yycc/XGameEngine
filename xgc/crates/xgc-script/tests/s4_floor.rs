//! S4 批模块「空回调循环下界」只读诊断：把 10k 实体脚本阶段的 24 ms 拆成
//! 视图刷新 / 挂载派发 / 批循环 / 行句柄 / 字段写入 / 事务结算各层下界。
//! 仅诊断用，Release 串行运行：
//! `cargo test --release -p xgc-script --test s4_floor -- --ignored --nocapture --test-threads=1`
//! 不改任何生产路径，不参与验收。

use std::time::{Duration, Instant};

use xgc_asset::{AssetPaths, SearchPaths};
use xgc_script::ScriptRuntime;
use xgc_world::{Script, Transform, World};

const ENTITIES: usize = 10_000;
const WARMUP: usize = 32;
const SAMPLES: usize = 48;

const SRC_EMPTY: &str = r#"
local M = {}
function M.update(batch) end
return M
"#;

const SRC_LEN: &str = r#"
local M = {}
function M.update(batch)
    local n = batch:len()
end
return M
"#;

const SRC_ITER: &str = r#"
local M = {}
function M.update(batch)
    for i = 1, batch:len() do
        local row = batch:entity(i)
    end
end
return M
"#;

const SRC_SET: &str = r#"
local M = {}
local field = "core.transform.position"
function M.update(batch)
    for i = 1, batch:len() do
        local row = batch:entity(i)
        row:set(field, {x = i, y = 1, z = 2})
    end
end
return M
"#;

const SRC_FULL: &str = r#"
local M = {}
local updates = 0
local field = "core.transform.position"

function M.update(batch)
    updates = updates + 1
    local offset = updates * 2
    for i = 1, batch:len() do
        local id = i - 1
        batch:entity(i):set(field, {x = id, y = updates, z = id % 17 + offset})
    end
end
return M
"#;

const SRC_ENT_EMPTY: &str = r#"
local id
function start(ctx)
    id = self_id(ctx)
end
function update(ctx) end
"#;

const SRC_ENT_FULL: &str = r#"
local id
function start(ctx)
    id = self_id(ctx)
    state_set(ctx, "updates", 0)
end

function update(ctx)
    local updates = state_get(ctx, "updates") + 1
    state_set(ctx, "updates", updates)
    set_pos(ctx, id, updates, id % 17 + updates * 2)
end
"#;

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn pct(sorted: &[Duration], rank: usize) -> f64 {
    ms(sorted[(sorted.len() * rank).div_ceil(100) - 1])
}

fn run(label: &str, entities: usize, source: Option<&str>) {
    let mut world = World::new();
    for _ in 0..entities {
        match source {
            Some(path) => {
                world.spawn((
                    Transform::default(),
                    Script {
                        paths: vec![path.into()],
                    },
                ));
            }
            None => {
                world.spawn((Transform::default(),));
            }
        }
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("xgc_s4_floor_{}_{nonce}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let script = match label {
        "empty" => Some(SRC_EMPTY),
        "len" => Some(SRC_LEN),
        "iter" => Some(SRC_ITER),
        "set" => Some(SRC_SET),
        "full" => Some(SRC_FULL),
        "ent_empty" => Some(SRC_ENT_EMPTY),
        "ent_full" => Some(SRC_ENT_FULL),
        _ => None,
    };
    if let Some(source) = script {
        std::fs::write(root.join("city.lua"), source).unwrap();
    }
    let assets = AssetPaths::new(&root, SearchPaths::default(), None);
    let mut runtime = ScriptRuntime::with_assets(assets);
    let dt = 1.0 / 60.0;

    // 首步含读盘 / 编译 / 挂载，单列出来，不与稳态计时混在一起。
    let start = Instant::now();
    runtime.run_frame(&mut world, dt);
    let first = start.elapsed();
    assert!(runtime.take_error().is_none(), "{label} 首步失败");
    let mounted = runtime.script_count();

    let mut samples = Vec::with_capacity(SAMPLES);
    for frame in 1..WARMUP + SAMPLES {
        let start = Instant::now();
        runtime.run_frame(&mut world, dt);
        let elapsed = start.elapsed();
        assert!(runtime.take_error().is_none(), "{label} 第 {frame} 步失败");
        if frame >= WARMUP {
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    println!(
        "S4FLOOR {label:9} entities={entities:5} mounted={mounted:5} first_ms={:.3} p50_ms={:.3} p95_ms={:.3} min_ms={:.3}",
        ms(first),
        pct(&samples, 50),
        pct(&samples, 95),
        ms(samples[0]),
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 单独测量批模块每步 10k 条 `SetField` 在事务层的成本：`world.plan`（校验+暂存）
/// 与 `world.apply`（写入+逆命令+逐实体 touch），不含视图刷新与 Lua。只用于定位
/// S4 24 ms 里事务结算占多少；命令构造在计时外，每轮复用同一批命令对象。
#[test]
#[ignore = "S4 事务层拆解诊断，Release 串行运行"]
fn s4_plan_apply_breakdown() {
    use xgc_world::{Command, ComponentId, Value};

    let mut world = World::new();
    for _ in 0..ENTITIES {
        world.spawn((Transform::default(),));
    }
    let mut ids = Vec::with_capacity(ENTITIES);
    world.for_each::<Transform>(|key, _| ids.push(world.entity(key).unwrap()));
    let field = "position";
    let mut commands: Vec<Command> = ids
        .into_iter()
        .map(|entity| Command::SetField {
            entity,
            component: ComponentId(0x0101),
            field: field.to_string(),
            value: Value::Vec3([1.0, 2.0, 3.0]),
        })
        .collect();

    let mut plan_samples = Vec::with_capacity(SAMPLES);
    let mut apply_samples = Vec::with_capacity(SAMPLES);
    for round in 0..(WARMUP + SAMPLES) {
        let t0 = Instant::now();
        let plan = world.plan(commands);
        let plan_time = t0.elapsed();
        let t1 = Instant::now();
        let applied = world.apply(&plan);
        let apply_time = t1.elapsed();
        assert!(applied.is_ok(), "事务应成功");
        commands = plan.commands;
        if round >= WARMUP {
            plan_samples.push(plan_time);
            apply_samples.push(apply_time);
        }
    }
    plan_samples.sort_unstable();
    apply_samples.sort_unstable();
    let total: Vec<Duration> = plan_samples
        .iter()
        .zip(&apply_samples)
        .map(|(a, b)| *a + *b)
        .collect();
    let mut total = total;
    total.sort_unstable();
    println!(
        "S4FLOOR breakdown entities={ENTITIES} plan_p50_ms={:.3} apply_p50_ms={:.3} total_p50_ms={:.3} plan_p95_ms={:.3} apply_p95_ms={:.3}",
        pct(&plan_samples, 50),
        pct(&apply_samples, 50),
        pct(&total, 50),
        pct(&plan_samples, 95),
        pct(&apply_samples, 95),
    );
}

#[test]
#[ignore = "S4 下界诊断，Release 串行运行"]
fn s4_floor() {
    // 无实体：运行时固定开销与空环下界。
    run("none", 0, None);
    // 10k 实体但无脚本：视图刷新 / 键排序 / 空世界下界。
    run("noscript", ENTITIES, None);
    // 批模块空回调、仅 len、仅 entity、仅 set、完整回调。
    run("empty", ENTITIES, Some("city.lua"));
    run("len", ENTITIES, Some("city.lua"));
    run("iter", ENTITIES, Some("city.lua"));
    run("set", ENTITIES, Some("city.lua"));
    run("full", ENTITIES, Some("city.lua"));
    // 逐实体空 update 与完整 update 对比（ctx 表 / 环境 / 钩子派发下界）。
    // 逐实体钩子每个实体挂一份 Lua VM，10k 份在诊断里装载/预热太重；按 1k 看每实体
    // 单价，10k 的完整数字由 script_city_10k 提供。
    run("ent_empty", 1_000, Some("city.lua"));
    run("ent_full", 1_000, Some("city.lua"));
}
