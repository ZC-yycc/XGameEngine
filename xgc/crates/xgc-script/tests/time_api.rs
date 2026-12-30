//! 脚本时间接口 `time_scale` / `set_time_scale`。
//!
//! 帧首先按倍率推进 `delta` 和 `time`。脚本写入倍率后当帧立即
//! 可读、对下一帧生效；0 冻结时间与固定步钩子，但 `update` 仍每帧运行，非有限
//! 倍率忽略，合法值夹在 `[0, 100]`。XGC 的固定步宿主把一帧固定步当作脚本帧，
//! 这里钉住脚本可见时钟的同口径语义。

#[path = "../../../tests/support/scratch.rs"]
mod scratch;
use scratch::Scratch;

use std::path::Path;

use xgc_script::ScriptRuntime;
use xgc_world::{Script, World};

fn write_script(dir: &Path, source: &str) {
    std::fs::write(dir.join("time.lua"), source).unwrap();
}

fn runtime_with_script(dir: &Path) -> (World, ScriptRuntime) {
    let mut world = World::new();
    world.spawn((Script {
        paths: vec!["time.lua".into()],
    },));
    (world, ScriptRuntime::new(dir))
}

#[test]
fn time_scale_round_trip_and_next_frame_scaling() {
    let dir = Scratch::new();
    write_script(
        &dir.0,
        r#"
local frame = 0
function update(ctx)
    frame = frame + 1
    if frame == 1 then
        assert(time_scale(ctx) == 1.0)
        assert(math.abs(delta(ctx) - 0.5) < 1e-6)
        assert(math.abs(time(ctx) - 0.5) < 1e-6)
        assert(set_time_scale(ctx, 0.25) == nil)
        assert(math.abs(time_scale(ctx) - 0.25) < 1e-6)
        assert(math.abs(delta(ctx) - 0.5) < 1e-6)
        assert(math.abs(time(ctx) - 0.5) < 1e-6)
    elseif frame == 2 then
        assert(math.abs(time_scale(ctx) - 0.25) < 1e-6)
        assert(math.abs(delta(ctx) - 0.125) < 1e-6)
        assert(math.abs(time(ctx) - 0.625) < 1e-6)
        assert(set_time_scale(ctx, 3.0) == nil)
        assert(math.abs(time_scale(ctx) - 3.0) < 1e-6)
    elseif frame == 3 then
        assert(math.abs(delta(ctx) - 1.5) < 1e-6)
        assert(math.abs(time(ctx) - 2.125) < 1e-6)
        assert(set_time_scale(ctx, 1.0) == nil)
    elseif frame == 4 then
        assert(math.abs(delta(ctx) - 0.5) < 1e-6)
        assert(math.abs(time(ctx) - 2.625) < 1e-6)
    end
end
"#,
    );
    let (mut world, mut runtime) = runtime_with_script(&dir.0);
    for _ in 0..4 {
        runtime.run_frame(&mut world, 0.5);
        assert!(runtime.take_error().is_none());
    }
}

#[test]
fn zero_time_scale_pauses_clock_and_fixed_update_but_keeps_update_running() {
    let dir = Scratch::new();
    write_script(
        &dir.0,
        r#"
local updates = 0
local fixed = 0
function update(ctx)
    updates = updates + 1
    if updates == 1 then
        assert(fixed == 0)
        assert(set_time_scale(ctx, 0) == nil)
        assert(time_scale(ctx) == 0)
    elseif updates == 2 then
        assert(fixed == 1)
        assert(delta(ctx) == 0)
        assert(math.abs(time(ctx) - 0.5) < 1e-6)
    elseif updates == 3 then
        assert(fixed == 1)
        assert(delta(ctx) == 0)
        assert(math.abs(time(ctx) - 0.5) < 1e-6)
        assert(set_time_scale(ctx, 1.0) == nil)
    elseif updates == 4 then
        assert(fixed == 1)
        assert(math.abs(delta(ctx) - 0.5) < 1e-6)
        assert(math.abs(time(ctx) - 1.0) < 1e-6)
    end
end
function fixed_update(ctx)
    fixed = fixed + 1
end
"#,
    );
    let (mut world, mut runtime) = runtime_with_script(&dir.0);
    for _ in 0..4 {
        runtime.run_frame(&mut world, 0.5);
        assert!(runtime.take_error().is_none());
    }
}

#[test]
fn time_scale_ignores_non_finite_and_clamps() {
    let dir = Scratch::new();
    write_script(
        &dir.0,
        r#"
local frame = 0
function update(ctx)
    frame = frame + 1
    if frame == 1 then
        assert(time_scale(ctx) == 1.0)
        set_time_scale(ctx, 0 / 0)
        assert(time_scale(ctx) == 1.0)
        set_time_scale(ctx, math.huge)
        assert(time_scale(ctx) == 1.0)
        set_time_scale(ctx, -5)
        assert(time_scale(ctx) == 0.0)
        set_time_scale(ctx, 250)
        assert(time_scale(ctx) == 100.0)
        set_time_scale(ctx, 1.0)
    end
end
"#,
    );
    let (mut world, mut runtime) = runtime_with_script(&dir.0);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    assert!(runtime.take_error().is_none());
}

#[test]
fn game_pause_mount_failure_rolls_back_and_scene_switch_releases_pause() {
    let dir = Scratch::new();
    write_script(
        &dir.0,
        "set_game_paused(nil,true)\nerror('bad initialization')",
    );
    let (mut world, mut runtime) = runtime_with_script(&dir.0);
    runtime.run_frame(&mut world, 0.1);
    assert!(runtime.take_error().unwrap().contains("bad initialization"));
    assert!(!runtime.game_paused());

    write_script(&dir.0, "function update(ctx) set_game_paused(ctx,true) end");
    let (mut world, mut runtime) = runtime_with_script(&dir.0);
    runtime.run_frame(&mut world, 0.1);
    assert!(runtime.take_error().is_none());
    assert!(runtime.game_paused());
    runtime.complete_scene_switch(&world, "next.json".into());
    assert!(!runtime.game_paused());
}
