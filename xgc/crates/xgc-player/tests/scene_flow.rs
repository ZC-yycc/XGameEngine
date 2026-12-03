//! 从播放器进程验证原生清单的关卡顺序和帧末切换。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_player::PlayerStats;
use xgc_store::{
    save_project, save_world, ProjectContent, ProjectManifest, SceneCatalog, SceneFile,
};
use xgc_world::{ComponentData, ComponentId, Script, Transform, World};

#[derive(Clone, Copy)]
struct Scene {
    key: &'static str,
    file: &'static str,
    script: &'static str,
    id: u64,
    x: f32,
}

const A: Scene = Scene {
    key: "Scenes/Hub.ron",
    file: "scenes/landing.json",
    script: "Scripts/a.lua",
    id: 11,
    x: 10.0,
};
const B: Scene = Scene {
    key: "Scenes/zone/B.ron",
    file: "scenes/maps/crossing.json",
    script: "Scripts/b.lua",
    id: 22,
    x: 20.0,
};
const C: Scene = Scene {
    key: "Scenes/final/C.ron",
    file: "scenes/end.json",
    script: "Scripts/c.lua",
    id: 33,
    x: 30.0,
};

const FLOW_A: &str = r#"
function start(ctx)
    log(ctx, 'SCENE_FLOW A start id=' .. self_id(ctx))
    assert(scene_count(ctx) == 3 and scene_index(ctx) == 0)
    assert(current_scene(ctx) == 'Scenes/Hub.ron')
end
function update(ctx)
    load_scene(ctx, 'Scenes/final/C.ron')
    load_scene(ctx, [[  Scenes\zone\B.ron  ]])
    assert(current_scene(ctx) == 'Scenes/Hub.ron' and scene_index(ctx) == 0)
    log(ctx, 'SCENE_FLOW A queued')
end
function on_destroy(ctx)
    assert(current_scene(ctx) == 'Scenes/Hub.ron')
    log(ctx, 'SCENE_FLOW A destroy id=' .. self_id(ctx))
end
"#;

const FLOW_B: &str = r#"
function start(ctx)
    assert(scene_count(ctx) == 3)
    log(ctx, 'SCENE_FLOW B start id=' .. self_id(ctx) .. ' current=['
        .. current_scene(ctx) .. '] index=' .. tostring(scene_index(ctx)))
end
function update(ctx)
    load_scene_at(ctx, 2)
    assert(scene_index(ctx) == 1)
end
function on_destroy(ctx)
    assert(scene_index(ctx) == 1)
    log(ctx, 'SCENE_FLOW B destroy id=' .. self_id(ctx))
end
"#;

const FLOW_C: &str = r#"
function start(ctx)
    assert(scene_count(ctx) == 3 and scene_index(ctx) == 2)
    assert(current_scene(ctx) == 'Scenes/final/C.ron')
    log(ctx, 'SCENE_FLOW C start id=' .. self_id(ctx))
end
function fixed_update(ctx)
    local p = pos(ctx)
    set_pos(ctx, p.x + 3, p.y, p.z)
    log(ctx, 'SCENE_FLOW C fixed id=' .. self_id(ctx))
end
"#;

const FAILING_A: &str = r#"
local tick = 0
function start(ctx)
    log(ctx, 'SCENE_FLOW A start id=' .. self_id(ctx))
    assert(scene_count(ctx) == 3 and scene_index(ctx) == 0)
end
function fixed_update(ctx)
    tick = tick + 1
    assert(current_scene(ctx) == 'Scenes/Hub.ron' and scene_index(ctx) == 0)
    local p = pos(ctx)
    set_pos(ctx, p.x + 1, p.y, p.z)
    log(ctx, 'SCENE_FLOW A fixed tick=' .. tick)
    load_scene_at(ctx, 2)
    if tick == 1 then
        load_scene(ctx, 'Scenes/Missing.ron')
    elseif tick == 2 then
        load_scene(ctx, 'Scenes/zone/B.ron')
    else
        load_scene_at(ctx, -1)
        load_scene_at(ctx, 3)
    end
end
function on_destroy(ctx)
    assert(current_scene(ctx) == 'Scenes/Hub.ron')
    log(ctx, 'SCENE_FLOW A destroy id=' .. self_id(ctx))
end
"#;

#[test]
fn native_player_commits_only_the_last_scene_request_at_step_end() {
    let project = Fixture::new(FLOW_A);
    let before = project.bytes();
    let markers = [
        "A start id=11",
        "A queued",
        "A destroy id=11",
        r"B start id=22 current=[  Scenes\zone\B.ron  ] index=1",
        "B destroy id=22",
        "C start id=33",
        "C fixed id=33",
    ];
    // 各进程从磁盘独立起跑，逐步核对世界和钩子前缀，避免只比较最终结果。
    for (frames, (scene, x, marker_count)) in
        [(A, 10.0, 0), (B, 20.0, 3), (C, 30.0, 5), (C, 33.0, 7)]
            .into_iter()
            .enumerate()
    {
        let run = play(project.path(), frames as u64, None);
        run.assert_world(scene, x);
        assert_eq!(run.markers(), &markers[..marker_count], "{}", run.stderr);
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
    assert_eq!(
        run.markers(),
        [
            "B start id=22 current=[Scenes/zone/B.ron] index=1",
            "B destroy id=22",
        ],
        "{}",
        run.stderr
    );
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
        assert!(failures[0].contains("切换场景 'Scenes/Missing.ron' 失败"));
        if let Some(failure) = failures.get(1) {
            assert!(failure.contains("切换场景 'Scenes/zone/B.ron' 失败"));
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

impl Scene {
    fn world(self, x: f32) -> World {
        let mut world = World::new();
        world.reserve_entity_ids(self.id);
        let key = world.spawn((
            Transform {
                position: [x, 0.0, 0.0],
                ..Transform::default()
            },
            Script {
                paths: vec![self.script.into()],
            },
        ));
        assert_eq!(world.entity(key).unwrap().raw(), self.id);
        world
    }
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(a: &str) -> Self {
        static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(0);
        let serial = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let path = std::env::temp_dir().join(format!(
            "xgc_player_scene_flow_{}_{}_{serial}",
            std::process::id(),
            time.as_nanos(),
        ));
        fs::create_dir(&path).unwrap();
        let fixture = Self(path);
        let root = fixture.path();
        fs::create_dir_all(root.join("Scripts")).unwrap();
        fs::create_dir_all(root.join("scenes/maps")).unwrap();
        for (scene, script) in [(A, a), (B, FLOW_B), (C, FLOW_C)] {
            fs::write(root.join(scene.script), script).unwrap();
            save_world(&root.join(scene.file), &scene.world(scene.x).world_data()).unwrap();
        }
        save_project(
            &root.join("project.xgc"),
            &ProjectManifest {
                format_version: xgc_store::PROJECT_FORMAT_VERSION,
                next_entity_id: 100,
                name: "scene-flow".into(),
                scene_catalog: SceneCatalog {
                    entry_scene: A.key.into(),
                    build_order: [A, B, C].map(|scene| scene.key.into()).to_vec(),
                    files: [C, A, B]
                        .map(|scene| SceneFile {
                            scene: scene.key.into(),
                            world: scene.file.into(),
                        })
                        .to_vec(),
                },
                content: ProjectContent {
                    models: "Resources".into(),
                    textures: "Resources".into(),
                    audio: "Resources".into(),
                    shaders: None,
                    prefabs: "Prefabs".into(),
                    scripts: "Scripts".into(),
                },
                search_paths: Vec::new(),
                input: None,
                render: Default::default(),
                quality: Default::default(),
                layers: Default::default(),
            },
        )
        .unwrap();
        fixture
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Vec<Vec<u8>> {
        std::iter::once("project.xgc")
            .chain(
                [A, B, C]
                    .into_iter()
                    .flat_map(|scene| [scene.file, scene.script]),
            )
            .map(|path| fs::read(self.path().join(path)).unwrap())
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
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
