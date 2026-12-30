//! 从播放器进程验证原生清单的关卡顺序和帧末切换。

#[path = "support/scene_flow.rs"]
mod fixture;

use std::fs;
use std::path::Path;
use std::process::Command;

use fixture::{Fixture, Scene, A, B, C, FLOW_A, FLOW_MARKERS, SELECTED_B_MARKERS};
use xgc_player::PlayerStats;
use xgc_store::{load_project, save_project, save_world};
use xgc_world::{ComponentData, ComponentId};

const FAILING_A: &str = r#"
local tick = 0
function start(ctx)
    log(ctx, 'SCENE_FLOW A start id=' .. self_id(ctx))
    assert(scene_count(ctx) == 3 and scene_index(ctx) == 0)
end
function fixed_update(ctx)
    tick = tick + 1
    assert(current_scene(ctx) == 'Scenes/Hub.json' and scene_index(ctx) == 0)
    local p = pos(ctx)
    set_pos(ctx, p.x + 1, p.y, p.z)
    log(ctx, 'SCENE_FLOW A fixed tick=' .. tick)
    load_scene_at(ctx, 2)
    if tick == 1 then
        load_scene(ctx, 'Scenes/Missing.json')
    elseif tick == 2 then
        load_scene(ctx, 'Scenes/zone/B.json')
    else
        load_scene_at(ctx, -1)
        load_scene_at(ctx, 3)
    end
end
function on_destroy(ctx)
    assert(current_scene(ctx) == 'Scenes/Hub.json')
    log(ctx, 'SCENE_FLOW A destroy id=' .. self_id(ctx))
end
"#;

#[test]
fn native_player_commits_only_the_last_scene_request_at_step_end() {
    let project = Fixture::new(FLOW_A);
    let before = project.bytes();
    // 各进程从磁盘独立起跑，逐步核对世界和钩子前缀，避免只比较最终结果。
    for (frames, (scene, x, marker_count)) in
        [(A, 10.0, 0), (B, 20.0, 3), (C, 30.0, 5), (C, 33.0, 7)]
            .into_iter()
            .enumerate()
    {
        let run = play(project.path(), frames as u64, None);
        run.assert_world(scene, x);
        assert_eq!(
            run.markers(),
            &FLOW_MARKERS[..marker_count],
            "{}",
            run.stderr
        );
        assert!(run.scene_failures().is_empty(), "{}", run.stderr);
        if frames == 3 {
            assert_eq!(run.stats.scripts, 1);
        }
    }
    assert_eq!(project.bytes(), before);
}

#[test]
fn selected_startup_scene_sets_the_logical_lua_context() {
    let project = Fixture::new(FLOW_A);
    // CLI 的选择器可用文件主干，Lua 看到的是启动场景登记的逻辑键。
    let manifest = project.path().join("project.xgc");
    let initial = play(&manifest, 0, Some("crossing"));
    initial.assert_world(B, 20.0);
    assert!(initial.markers().is_empty(), "{}", initial.stderr);

    let run = play(&manifest, 1, Some("crossing"));
    run.assert_world(C, 30.0);
    assert_eq!(run.markers(), SELECTED_B_MARKERS, "{}", run.stderr);
    assert!(run.scene_failures().is_empty(), "{}", run.stderr);
}

#[test]
fn failed_loads_leave_the_old_scene_running_and_bad_indices_leave_its_request_intact() {
    let project = Fixture::new(FAILING_A);
    let mut broken = B.world(20.0).world_data();
    // 清单和 JSON 都有效。只有实际恢复世界时才会发现未注册的组件。
    broken.entities[0].components.push(ComponentData {
        component: ComponentId(60_000),
        fields: Vec::new(),
    });
    save_world(&project.path().join(B.file), &broken).unwrap();
    let before = project.bytes();
    let markers = [
        "A start id=11",
        "A fixed tick=1",
        "A fixed tick=2",
        "A fixed tick=3",
        "A destroy id=11",
        "C start id=33",
        "C fixed id=33",
    ];
    let expected = [(A, 11.0, 2), (A, 12.0, 3), (C, 30.0, 5), (C, 33.0, 7)];
    for (index, (scene, x, marker_count)) in expected.into_iter().enumerate() {
        let run = play(project.path(), index as u64 + 1, None);
        run.assert_world(scene, x);
        assert_eq!(run.markers(), &markers[..marker_count], "{}", run.stderr);
        let failures = run.scene_failures();
        assert_eq!(failures.len(), (index + 1).min(2), "{}", run.stderr);
        assert!(failures[0].contains("切换场景 'Scenes/Missing.json' 失败"));
        if let Some(failure) = failures.get(1) {
            assert!(failure.contains("切换场景 'Scenes/zone/B.json' 失败"));
            assert!(failure.contains("组件未注册：60000"), "{failure}");
        }
        if index >= 2 {
            for diagnostic in ["load_scene_at(-1) 失败", "load_scene_at(3) 越界"] {
                assert_eq!(run.stderr.matches(diagnostic).count(), 1, "{}", run.stderr);
            }
        }
    }
    assert_eq!(project.bytes(), before);
}

#[test]
fn player_replay_delivers_ordered_edges_and_records_the_committed_scene() {
    let project = Fixture::new(
        r#"
local step = 0
function fixed_update(ctx)
    step = step + 1
    assert(action_pressed(ctx, 'Gate') == (step < 3))
    assert(action_released(ctx, 'Gate') == (step ~= 2))
    assert(action_down(ctx, 'Gate') == (step == 2))
    if step == 3 then load_scene_at(ctx, 1) end
end
"#,
    );
    let manifest_path = project.path().join("project.xgc");
    let mut manifest = load_project(&manifest_path).unwrap();
    manifest.input = Some("input.json".into());
    save_project(&manifest_path, &manifest).unwrap();
    fs::write(
        project.path().join("input.json"),
        r#"InputMap(actions: {"Gate": [Key(Enter)]})"#,
    )
    .unwrap();
    let before = project.bytes();
    let sandbox = project.path().parent().unwrap();
    let input = sandbox.join("input.txt");
    let out = sandbox.join("replay");
    fs::write(
        &input,
        "frames 3\n1 Enter down\n1 Enter up\n2 Enter down\n3 Enter up\n",
    )
    .unwrap();
    let replay = |frames| {
        Command::new(env!("CARGO_BIN_EXE_xgc-player"))
            .arg(project.path())
            .args([frames, "--replay"])
            .arg(&input)
            .arg(&out)
            .output()
            .unwrap()
    };

    assert_eq!(replay("2").status.code(), Some(2));
    assert!(!out.exists());
    let run = replay("3");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let expected_hash = B.world(20.0).state_hash();
    assert_eq!(
        String::from_utf8(run.stdout).unwrap().trim(),
        format!("xgc-player: frames=3 entities=1 scripts=0 hash={expected_hash:016x}")
    );
    let trace_path = out.join("trace.txt");
    let trace = fs::read_to_string(&trace_path).unwrap();
    let rows: Vec<_> = trace.lines().collect();
    assert_eq!(rows.len(), 4);
    assert!(rows[1].starts_with(&format!("1\t0\t{:?}\t", A.key)));
    assert!(rows[2].starts_with(&format!("2\t0\t{:?}\t", A.key)));
    assert!(rows[3].starts_with(&format!("3\t1\t{:?}\t1\t{expected_hash:016x}\t", B.key)));
    assert_eq!(replay("3").status.code(), Some(2));
    assert_eq!(fs::read_to_string(trace_path).unwrap(), trace);
    assert_eq!(project.bytes(), before);
}

struct Run {
    stats: PlayerStats,
    stderr: String,
}

impl Run {
    fn markers(&self) -> Vec<&str> {
        self.stderr
            .lines()
            .filter_map(|line| line.strip_prefix("[lua] SCENE_FLOW "))
            .collect()
    }

    fn scene_failures(&self) -> Vec<&str> {
        self.stderr
            .lines()
            .filter(|line| line.contains("切换场景 '") && line.contains("失败"))
            .collect()
    }

    fn assert_world(&self, scene: Scene, x: f32) {
        // 直接用已知的实体 ID 与坐标组世界，独立于播放器场景读取和脚本调度。
        assert_eq!(self.stats.entities, 1);
        assert!(self.stats.scripts <= 1, "{}", self.stderr);
        assert_eq!(
            self.stats.state_hash,
            scene.world(x).state_hash(),
            "期望 {} 实体 {} 坐标 x={x}\n{}",
            scene.key,
            scene.id,
            self.stderr
        );
    }
}

fn play(path: &Path, frames: u64, selector: Option<&str>) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgc-player"));
    command.arg(path).arg(frames.to_string());
    if let Some(selector) = selector {
        command.args(["--scene", selector]);
    }
    let output = command.output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success(),
        "{output_status}\n{stdout}\n{stderr}",
        output_status = output.status
    );
    let fields: Vec<_> = stdout.split_whitespace().collect();
    let ["xgc-player:", frame_field, entity_field, script_field, hash_field] = fields.as_slice()
    else {
        panic!("播放器输出错误：{stdout}");
    };
    let stats = PlayerStats {
        frames: frame_field
            .strip_prefix("frames=")
            .unwrap()
            .parse()
            .unwrap(),
        entities: entity_field
            .strip_prefix("entities=")
            .unwrap()
            .parse()
            .unwrap(),
        scripts: script_field
            .strip_prefix("scripts=")
            .unwrap()
            .parse()
            .unwrap(),
        state_hash: u64::from_str_radix(hash_field.strip_prefix("hash=").unwrap(), 16).unwrap(),
    };
    assert_eq!(stats.frames, frames);
    Run { stats, stderr }
}
#[test]
fn replay_report_links_first_failure_and_strips_private_text() {
    let broken="local step=0\nfunction fixed_update(ctx)\nstep=step+1\nif step==2 then error('private-path-and-secret') end\nend";
    // 切关失败会保留旧关并继续，脚本错误中止当前步，启动失败没有执行步。
    for (script, code, step, completed) in [
        (FAILING_A, "SceneLoad", 1, 4),
        (broken, "ScriptHook", 2, 1),
        (FLOW_A, "Startup", 0, 0),
    ] {
        let project = Fixture::new(script);
        let before = project.bytes();
        let root = project.path().parent().unwrap();
        let input = root.join("events");
        let out = root.join("record");
        fs::write(
            &input,
            "# private-path-and-secret\nframes 4\n1 D down # private\n3 D up\n",
        )
        .unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xgc-player"));
        cmd.arg(project.path());
        if step == 0 {
            cmd.args(["--scene", "private-path-and-secret"]);
        }
        let result = cmd
            .args(["4", "--replay"])
            .arg(&input)
            .arg(&out)
            .output()
            .unwrap();
        assert_eq!(
            result.status.success(),
            completed == 4,
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let raw = fs::read_to_string(out.join("report.json")).expect("缺少结构化首错报告");
        assert!(!raw.contains("private") && !raw.contains("Users") && !raw.contains("Scripts"));
        let report: serde_json::Value = serde_json::from_str(&raw).unwrap();
        eprintln!("{report}");
        assert_eq!(report["first"]["code"], code);
        assert_eq!(report["first"]["step"], step);
        assert_eq!(report["completed"], completed);
        assert_eq!(report["player"].as_str().unwrap().len(), 64);
        if step > 0 {
            assert_eq!(report["source"], "Project");
            assert_eq!(report["manifest"].as_str().unwrap().len(), 64);
        }
        if step == 2 {
            assert_eq!(report["first"]["entity"], 11);
            assert_eq!(report["first"]["line"], 4);
        }
        assert_eq!(
            fs::read_to_string(out.join("input.txt")).unwrap(),
            "frames 4\n1 D down\n3 D up\n"
        );
        assert_eq!(before, project.bytes());
    }
}
