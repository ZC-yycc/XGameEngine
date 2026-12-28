//! 用真实 XGame 角色场景对表。窗口侧通过 egui 事件驱动实际固定步。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use eframe::egui;
use xgc_host::ScriptedRunner;
use xgc_sim::{InputState, KeyCode};
use xgc_world::{CharacterController, Name, Transform, Velocity};

use super::PlayerApp;
use crate::{PlayerStats, PlayingScene, TestPluginGrant};

const FRAMES: usize = 264;
const HOLD_JUMP: usize = 84;
const AUTO_REPEAT: usize = 166;
const RELEASE_JUMP: usize = 170;
const TAP_JUMP: usize = 178;
const AIR_TAP: usize = 195;
const CHILD_ENV: &str = "XGC_PLAYABLE_CAPTURE_CHILD";
const TEST_NAME: &str = "window::playable_input::real_character_input_matches";
const LUA_ENTER: &str = "[lua] 进入触发区：Player";
const LUA_EXIT: &str = "[lua] 离开触发区：Player";

// 每条记录对应一次重绘。两次重绘之间可以没有固定步。
fn changes(frame: usize) -> &'static [(KeyCode, bool)] {
    use KeyCode::{KeyA, KeyD, KeyS, KeyW, Space};
    match frame {
        10 => &[(KeyW, true)],
        16 => &[(KeyW, false)],
        20 => &[(KeyS, true)],
        26 => &[(KeyS, false)],
        30 => &[(KeyA, true)],
        36 => &[(KeyA, false)],
        40 => &[(KeyD, true)],
        77 => &[(KeyD, false)],
        HOLD_JUMP | AUTO_REPEAT => &[(Space, true)],
        RELEASE_JUMP => &[(Space, false)],
        TAP_JUMP | AIR_TAP => &[(Space, true), (Space, false)],
        _ => &[],
    }
}

fn replay_steps() -> Vec<Vec<InputState>> {
    let mut held = InputState::default();
    let mut steps = Vec::with_capacity(FRAMES);
    for frame in 0..FRAMES {
        let mut snapshots = Vec::new();
        for &(key, pressed) in changes(frame) {
            if pressed {
                held.keys.insert(key);
            } else {
                held.keys.remove(&key);
            }
            snapshots.push(held.clone());
        }
        steps.push(snapshots);
    }
    steps
}

fn egui_key(key: KeyCode) -> egui::Key {
    match key {
        KeyCode::KeyW => egui::Key::W,
        KeyCode::KeyA => egui::Key::A,
        KeyCode::KeyS => egui::Key::S,
        KeyCode::KeyD => egui::Key::D,
        KeyCode::Space => egui::Key::Space,
        _ => unreachable!("本用例仅使用 WASD 和 Space"),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Sample {
    frame: u64,
    revision: u64,
    state_hash: u64,
    position: [u32; 3],
    velocity: [u32; 3],
    grounded: bool,
    jump_requested: bool,
    // (触发区是接收者, 进入)
    trigger_edges: Vec<(bool, bool)>,
}

impl Sample {
    fn pos(&self, axis: usize) -> f32 {
        f32::from_bits(self.position[axis])
    }

    fn vy(&self) -> f32 {
        f32::from_bits(self.velocity[1])
    }
}

struct Run {
    samples: Vec<Sample>,
    stats: PlayerStats,
}

fn sample(frame: u64, runner: &ScriptedRunner, label: &str) -> Sample {
    let world = runner.world();
    let mut player = None;
    let mut zone = None;
    world.for_each::<Name>(|key, name| {
        let slot = match name.value.as_str() {
            "Player" => &mut player,
            "Trigger Zone" => &mut zone,
            _ => return,
        };
        assert!(
            slot.replace(key).is_none(),
            "[BOOT] {label} 重名：{}",
            name.value
        );
    });
    let player = player.unwrap_or_else(|| panic!("[BOOT] {label} 缺少 Player"));
    let zone = zone.unwrap_or_else(|| panic!("[BOOT] {label} 缺少 Trigger Zone"));
    let controller = world
        .get::<CharacterController>(player)
        .unwrap_or_else(|| panic!("[BOOT] {label} Player 缺少角色控制器"));
    let position = world
        .get::<Transform>(player)
        .unwrap_or_else(|| panic!("[BOOT] {label} Player 缺少 Transform"))
        .position;
    let velocity = world
        .get::<Velocity>(player)
        .unwrap_or_else(|| panic!("[BOOT] {label} 帧 {frame} Player 缺少 Velocity"))
        .linear;
    assert!(
        position.into_iter().chain(velocity).all(f32::is_finite),
        "[GROUND] {label} 帧 {frame} 出现非有限位置或速度"
    );
    let player_id = world.entity(player).expect("Player ID");
    let zone_id = world.entity(zone).expect("Trigger Zone ID");
    let trigger_edges = world
        .collision_events()
        .iter()
        .filter_map(|event| match (event.entity, event.other) {
            (a, b) if a == zone_id && b == player_id => Some((true, event.enter)),
            (a, b) if a == player_id && b == zone_id => Some((false, event.enter)),
            _ => None,
        })
        .collect();
    Sample {
        frame,
        revision: world.revision(),
        state_hash: world.state_hash(),
        position: position.map(f32::to_bits),
        velocity: velocity.map(f32::to_bits),
        grounded: controller.grounded,
        jump_requested: controller.jump,
        trigger_edges,
    }
}

fn run_window(
    path: &Path,
    scene: Option<&str>,
    label: &str,
    steps: &[Vec<InputState>],
    catch_up: bool,
) -> Run {
    let grant = TestPluginGrant::from_env();
    let trust = grant.trust();
    let mut app = PlayerApp::new(crate::Launch::new(path, scene, None).unwrap(), trust, None);
    assert!(app.error.is_none(), "[BOOT] {label} {:?}", app.error);
    assert!(app.input_map.is_some(), "[BOOT] {label} 缺少清单输入");
    let dt = Duration::from_secs_f32(app.runner.as_ref().expect("runner").fixed_dt());
    let context = egui::Context::default();
    let mut samples = Vec::with_capacity(steps.len());
    let mut frame = 0;
    while frame < steps.len() {
        assert_eq!(
            changes(frame).len(),
            steps[frame].len(),
            "[FRAME] {label} 帧 {frame} 样本数"
        );
        for (&(key, pressed), headless_state) in changes(frame).iter().zip(&steps[frame]) {
            let key = egui_key(key);
            let _ = context.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: frame == AUTO_REPEAT,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| app.input.sample(ctx, None),
            );
            assert_eq!(
                app.input.gameplay(),
                headless_state,
                "[FRAME] {label} 帧 {frame} 按住状态"
            );
            assert!(
                app.tick(Duration::ZERO).is_some(),
                "[FRAME] {label} 重绘失败"
            );
            assert_eq!(app.frames, frame as u64, "[FRAME] {label} 重绘提前推进");
        }
        let due = if catch_up && frame == TAP_JUMP {
            let due = (steps.len() - frame).min(3);
            assert!(steps[frame + 1..frame + due].iter().all(Vec::is_empty));
            due
        } else {
            1
        };
        if app.tick(dt * due as u32).is_none() {
            panic!("[FRAME] {label} 固定步 {frame} 失败：{:?}", app.error);
        }
        frame += due;
        assert_eq!(app.frames, frame as u64, "[FRAME] {label} 窗口固定步数");
        let runner = app.runner.as_ref().expect("runner");
        samples.push(sample(app.frames - 1, runner, label));
    }
    let runner = app.runner.as_ref().expect("runner");
    Run {
        samples,
        stats: PlayerStats {
            frames: app.frames,
            entities: runner.world().len(),
            scripts: runner.script_count(),
            state_hash: runner.world().state_hash(),
        },
    }
}

fn run_headless(path: &Path, scene: Option<&str>, label: &str, steps: &[Vec<InputState>]) -> Run {
    let grant = TestPluginGrant::from_env();
    let trust = grant.trust();
    let loaded =
        crate::load_scene(path, scene).unwrap_or_else(|err| panic!("[BOOT] {label} {err}"));
    let PlayingScene { runner, input, .. } = loaded
        .runner(trust, true, xgc_store::DataScope::Automation)
        .unwrap_or_else(|err| panic!("[BOOT] {label} {err}"));
    let map = input.unwrap_or_else(|| panic!("[BOOT] {label} 缺少清单输入"));
    let mut samples = Vec::with_capacity(steps.len());
    let stats = crate::run_headless_steps(runner, steps.len() as u64, |runner, step| {
        // 同一步的按下和释放分别进入锁存器，末样本只决定按住态。
        for state in &steps[step as usize - 1] {
            runner.apply_input(&map, state);
        }
        let frame = runner.step()?;
        assert_eq!(frame, samples.len() as u64, "[FRAME] {label} 无头帧号");
        samples.push(sample(frame, runner, label));
        Ok(())
    })
    .unwrap_or_else(|err| panic!("[HEADLESS] {label} {err}"));
    Run { samples, stats }
}

fn assert_movement(samples: &[Sample], label: &str) {
    // 原脚本的 5 m/s 在 60 Hz 下每步约走 0.083 m，意图从次步开始生效。
    for (key, from, until, axis, other, sign, expected) in [
        ("W", 10, 16, 2, 0, 1.0, 0.5),
        ("S", 20, 26, 2, 0, -1.0, 0.5),
        ("A", 30, 36, 0, 2, -1.0, 0.5),
        ("D", 40, 77, 0, 2, 1.0, 37.0 / 12.0),
    ] {
        let displacement = samples[until].pos(axis) - samples[from].pos(axis);
        assert!(
            (displacement * sign - expected).abs() < 0.10,
            "[WASD] {label} {key} 位移 {displacement}"
        );
        assert!(
            (samples[from].pos(axis) - samples[from - 1].pos(axis)).abs() < 0.01,
            "[FRAME] {label} {key} 提前移动"
        );
        assert!(
            (samples[from + 1].pos(axis) - samples[from].pos(axis)) * sign > 0.04,
            "[FRAME] {label} {key} 次步未移动"
        );
        assert!(
            (samples[until + 1].pos(axis) - samples[until].pos(axis)).abs() < 0.01,
            "[WASD] {label} {key} 释放后仍动"
        );
        assert!(
            samples[from..=until].iter().all(|row| row.grounded
                && row.pos(1).abs() < 0.035
                && (row.pos(other) - samples[from].pos(other)).abs() < 0.035),
            "[WASD] {label} {key} 平地运动偏离"
        );
    }
    let end_x = samples[77].pos(0);
    assert!(
        (2.48..2.68).contains(&end_x),
        "[TRIGGER] {label} 穿越终点 {end_x}"
    );
    assert!(
        samples[77..]
            .iter()
            .all(|row| (row.pos(0) - end_x).abs() < 0.02 && row.pos(2).abs() < 0.035),
        "[WASD] {label} 全部释放后仍有水平漂移"
    );
}

fn assert_trigger(samples: &[Sample], label: &str) {
    // 传感器的 X 边界是 1.1 和 2.1 m，角色胶囊半径 0.3 m。
    for zone_is_receiver in [true, false] {
        let edges: Vec<_> = samples
            .iter()
            .flat_map(|row| row.trigger_edges.iter().map(move |&edge| (row, edge)))
            .filter(|&(_, (receiver, _))| receiver == zone_is_receiver)
            .collect();
        let [(entry, (_, true)), (exit, (_, false))] = edges.as_slice() else {
            panic!("[TRIGGER] {label} 接收方向={zone_is_receiver} 边沿={edges:?}");
        };
        assert!(
            entry.frame < exit.frame
                && exit.frame <= 77
                && (0.72..1.05).contains(&entry.pos(0))
                && (2.32..2.62).contains(&exit.pos(0)),
            "[TRIGGER] {label} 次序或几何不符，进入 {entry:?}，退出 {exit:?}"
        );
    }
    assert!(
        samples
            .iter()
            .all(|row| row.trigger_edges.len() == 2 || row.trigger_edges.is_empty()),
        "[TRIGGER] {label} 双向事件必须在同一步出现"
    );
}

fn assert_jump(samples: &[Sample], label: &str) {
    let takeoffs: Vec<_> = (1..samples.len())
        .filter(|&frame| samples[frame - 1].grounded && !samples[frame].grounded)
        .collect();
    assert_eq!(
        takeoffs,
        [HOLD_JUMP + 1, TAP_JUMP + 1],
        "[JUMP] {label} 起跳帧"
    );
    for press in [HOLD_JUMP, TAP_JUMP] {
        assert!(
            samples[press].grounded && samples[press].jump_requested,
            "[JUMP] {label} 帧 {press} 未请求起跳"
        );
        let launch = &samples[press + 1];
        assert!(
            !launch.grounded && launch.vy() > 4.5 && launch.pos(1) > 0.07,
            "[JUMP] {label} 起跳帧 {launch:?}"
        );
        let landed = (press + 2..samples.len())
            .find(|&frame| samples[frame].grounded)
            .unwrap_or_else(|| panic!("[JUMP] {label} 帧 {press} 起跳后未落地"));
        let air = &samples[press + 1..landed];
        let apex = air.iter().map(|row| row.pos(1)).fold(0.0, f32::max);
        assert!(
            (1.2..1.8).contains(&apex),
            "[JUMP] {label} 帧 {press} 最高点 {apex}"
        );
        assert!(
            air.iter().any(|row| row.vy() < -0.5),
            "[JUMP] {label} 帧 {press} 未下降"
        );
        assert!(
            (55..78).contains(&(landed - press)),
            "[JUMP] {label} 落地帧 {landed}"
        );
        assert!(
            samples[landed].pos(1).abs() < 0.035 && samples[landed].vy().abs() < 0.035,
            "[JUMP] {label} 未稳落地"
        );
    }
    assert!(
        samples[AUTO_REPEAT - 8..TAP_JUMP]
            .iter()
            .all(|row| row.grounded && !row.jump_requested),
        "[JUMP] {label} 落地仍按住 Space 或按键自动重复时又起跳"
    );
    assert!(
        !samples[AIR_TAP].grounded && !samples[AIR_TAP].jump_requested,
        "[JUMP] {label} 空中重复短按"
    );
}

fn assert_trajectory(run: &Run, label: &str) {
    assert_eq!(
        (run.stats.entities, run.stats.scripts),
        (6, 2),
        "[BOOT] {label}"
    );
    assert_eq!(run.stats.frames, FRAMES as u64, "[FRAME] {label}");
    let samples = &run.samples;
    assert_eq!(samples.len(), FRAMES, "[FRAME] {label}");
    assert!(
        samples
            .iter()
            .enumerate()
            .all(|(frame, row)| row.frame == frame as u64),
        "[FRAME] {label} 采样帧号"
    );
    assert!(
        samples[..10]
            .iter()
            .all(|row| row.grounded && row.pos(1).abs() < 0.035 && row.vy().abs() < 0.035),
        "[GROUND] {label} 起始十步应稳定落地"
    );
    assert!(
        samples[0].pos(0).abs() < 0.01 && samples[0].pos(2).abs() < 0.01,
        "[GROUND] {label} 出生点"
    );
    assert_movement(samples, label);
    assert_trigger(samples, label);
    assert_jump(samples, label);
    assert!(
        samples[FRAMES - 8..]
            .iter()
            .all(|row| row.grounded && !row.jump_requested),
        "[GROUND] {label} 末尾落地"
    );
}

fn fixture(var: &str) -> PathBuf {
    let path = std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("[FIXTURE] 缺少 {var}"));
    assert!(
        path.is_dir(),
        "[FIXTURE] {var} 目录不存在：{}",
        path.display()
    );
    path
}

fn check_fixtures(native: &Path, cooked: &Path) {
    let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    assert!(
        native.join("project.xgc").is_file(),
        "[FIXTURE] 缺少原生项目清单"
    );
    let manifest = xgc_asset::verify_manifest(cooked).unwrap().unwrap();
    let xgc_asset::CookContent::Playable { scene_catalog, .. } = manifest.content else {
        panic!("[FIXTURE] 角色测试需要可运行的游戏包");
    };
    assert_eq!(
        scene_catalog
            .select(Some("scenes/character.json"))
            .unwrap()
            .0
            .scene,
        "scenes/character.json"
    );
    for name in [
        "input.ron",
        "Scripts/Character/player.lua",
        "Scripts/Character/trigger.lua",
    ] {
        let read = |root: &Path| {
            let path = root.join(name);
            std::fs::read(&path).unwrap_or_else(|err| panic!("[FIXTURE] {}：{err}", path.display()))
        };
        let expected = read(&original);
        assert_eq!(
            read(native),
            expected,
            "[FIXTURE] 原生 {name} 与 XGame 不符"
        );
        assert_eq!(
            read(cooked),
            expected,
            "[FIXTURE] cooked {name} 与 XGame 不符"
        );
    }
}

fn compare(expected: &Run, actual: &Run, stage: &str, label: &str) {
    assert_eq!(
        expected.samples.len(),
        actual.samples.len(),
        "[{stage}] {label} 样本数"
    );
    for (expected, actual) in expected.samples.iter().zip(&actual.samples) {
        assert_eq!(
            expected, actual,
            "[{stage}] {label} 首个分歧帧 {}",
            expected.frame
        );
    }
    assert_eq!(expected.stats, actual.stats, "[{stage}] {label} 终态统计");
}

fn assert_lua_logs() {
    // 脚本 log 写到 stderr，单独启动同一测试以检查各次运行的实际钩子输出。
    let output = Command::new(std::env::current_exe().expect("libtest 路径"))
        .args([TEST_NAME, "--exact", "--ignored", "--nocapture"])
        .env(CHILD_ENV, "1")
        .output()
        .expect("[LUA] 启动回归子进程");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "角色验证进程退出 {}\n{}\n{stderr}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );
    let sections: Vec<_> = stderr.split("[playable-case] ").skip(1).collect();
    assert_eq!(sections.len(), 8, "[LUA] 应捕获 8 次独立运行\n{stderr}");
    let mut reference = None;
    for section in sections {
        let (case, lines) = section.split_once('\n').expect("[LUA] 缺少用例换行");
        let (lines, _) = lines
            .split_once("[playable-case-end]")
            .expect("[LUA] 缺少结束标记");
        let logs: Vec<_> = lines
            .lines()
            .filter(|line| line.starts_with("[lua] "))
            .collect();
        let trigger_logs: Vec<_> = logs
            .iter()
            .copied()
            .filter(|line| {
                line.starts_with("[lua] 进入触发区：") || line.starts_with("[lua] 离开触发区：")
            })
            .collect();
        assert_eq!(trigger_logs, [LUA_ENTER, LUA_EXIT], "[LUA] {case}\n{lines}");
        if let Some(expected) = &reference {
            assert_eq!(&logs, expected, "[LUA] {case} 日志顺序或内容分歧");
        } else {
            reference = Some(logs);
        }
    }
    for line in stderr
        .lines()
        .filter(|line| line.starts_with("[playable-result] "))
    {
        println!("{line}");
    }
}

#[test]
#[ignore = "需要原生 XGame 项目、包与明确的插件授权"]
fn real_character_input_matches() {
    if std::env::var_os(CHILD_ENV).is_none() {
        assert_lua_logs();
        return;
    }

    let native = fixture("XGC_PLAYABLE_NATIVE");
    let cooked = fixture("XGC_PLAYABLE_COOKED");
    check_fixtures(&native, &cooked);
    let steps = replay_steps();
    let mut reference = None;
    for (source, path, scene) in [
        ("native", native.as_path(), Some("scenes/character.json")),
        ("cooked", cooked.as_path(), Some("scenes/character.json")),
    ] {
        for host in ["headless", "window"] {
            let mut first = None;
            for repeat in 1..=2 {
                let label = format!("{source}/{host}/{repeat}");
                eprintln!("[playable-case] {label}");
                let run = if host == "window" {
                    run_window(path, scene, &label, &steps, false)
                } else {
                    run_headless(path, scene, &label, &steps)
                };
                eprintln!("[playable-case-end]");
                assert_trajectory(&run, &label);
                let sample = run.samples.last().expect("有终态样本");
                eprintln!(
                    "[playable-result] {label} steps={} entities={} scripts={} revision={} hash={:016x}",
                    run.stats.frames,
                    run.stats.entities,
                    run.stats.scripts,
                    sample.revision,
                    sample.state_hash
                );
                if let Some(expected) = &first {
                    compare(expected, &run, "REPEAT", &label);
                } else {
                    if let Some(expected) = &reference {
                        compare(expected, &run, "PARITY", &label);
                    }
                    first = Some(run);
                }
            }
            if reference.is_none() {
                reference = first;
            }
        }
        // 用不同终点的前缀观察补跑中的每一步，无需给窗口添加采样接口。
        let reference = reference.as_ref().expect("有基准轨迹");
        for due in 1..=3 {
            let frame = TAP_JUMP + due - 1;
            let short = run_window(path, scene, source, &steps[..=frame], true);
            assert_eq!(
                short.samples.last(),
                Some(&reference.samples[frame]),
                "[FRAME] {source} 补跑 {due} 步"
            );
        }
    }
}
