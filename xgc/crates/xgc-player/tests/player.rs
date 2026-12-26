//! 播放器：cooked 世界 + 相对路径脚本可跑帧。

use std::path::{Path, PathBuf};

use xgc_asset::{CookRuntime, PackTarget};
use xgc_player::{run_headless, NativePluginTrust};
use xgc_world::{Script, Transform, World};

fn package(root: &Path, world: &World, assets: &[&str]) -> PathBuf {
    let out = root.join("cooked");
    let target = PackTarget::prepare(root, &[], &out).unwrap();
    let mut catalog = xgc_store::SceneCatalog::from_world_paths("fixture.json", ["fixture.json"]);
    catalog.files[0].world = xgc_asset::cooked_world_path("fixture.json").unwrap();
    let data = world.world_data();
    xgc_asset::pack_project(
        &target,
        CookRuntime::default(),
        xgc_asset::CookContent::Playable {
            next_entity_id: data.next_id,
            scene_catalog: catalog,
            native_plugins: Vec::new(),
        },
        Default::default(),
        |_, _| Ok(assets.iter().map(ToString::to_string).collect()),
        |_, _, _| panic!("夹具不引用预制体"),
        |_, path| xgc_store::save_world_binary(path, &data).map_err(|err| err.to_string()),
    )
    .unwrap();
    out
}

#[test]
fn runs_cooked_world_and_scripts() {
    let dir = std::env::temp_dir().join(format!(
        "xgc_player_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("move.lua"),
        "function update(ctx)\n  xgc.set(self_id(ctx), 'core.transform', 'scale', {x=2, y=2, z=2})\n  set_pos(ctx, 3, 0, 0)\nend\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("finish.lua"),
        "function update(ctx) set_pos(ctx, 7, 0, 0) end",
    )
    .unwrap();
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        Script {
            paths: vec!["move.lua".into(), "finish.lua".into()],
        },
    ));
    let id = world.entity(key).unwrap();
    let cooked = package(&dir, &world, &["move.lua", "finish.lua"]);
    let stats = run_headless(&cooked, 3, None, NativePluginTrust::default()).unwrap();
    // 无插件包的许可集合也必须精确匹配，不能默许多余授权。
    let grant = format!("{}:{}", "0".repeat(64), "1".repeat(64));
    for (value, status, message) in [
        (grant.as_str(), 1, "多余授权"),
        ("*", 2, "64 位小写十六进制"),
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_xgc-player"))
            .arg(&cooked)
            .args(["3", "--trust-native-plugin", value])
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(status), "{stderr}");
        assert!(
            output.stdout.is_empty() && stderr.contains(message),
            "{stderr}"
        );
    }
    assert_eq!(stats.frames, 3);
    assert_eq!(stats.entities, 1);
    assert_eq!(stats.scripts, 2);
    let mut expected = World::new();
    expected.restore_world_data(&world.world_data()).unwrap();
    let target = expected.key(id).unwrap();
    let transform = expected.get_mut::<Transform>(target).unwrap();
    transform.position = [7.0, 0.0, 0.0];
    transform.scale = [2.0; 3];
    assert_eq!(stats.state_hash, expected.state_hash());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn headless_player_reports_the_frame_and_script_error() {
    let dir = std::env::temp_dir().join(format!(
        "xgc_player_script_error_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("broken.lua"),
        "function update(ctx) error('fixture failure') end",
    )
    .unwrap();
    let mut world = World::new();
    world.spawn((Script {
        paths: vec!["broken.lua".into()],
    },));
    let cooked = package(&dir, &world, &["broken.lua"]);
    let result = run_headless(&cooked, 3, None, NativePluginTrust::default());
    std::fs::remove_dir_all(&dir).unwrap();
    let error = result.expect_err("脚本帧失败时应拒绝报告成功");
    for text in ["第 1 帧", "broken.lua", "fixture failure"] {
        assert!(error.contains(text), "缺 {text}：{error}");
    }
}

#[test]
fn player_applies_root_motion_in_the_same_order_as_the_cli() {
    use xgc_render::MeshCache;
    use xgc_sim::{apply_root_motion, Simulation};
    use xgc_world::{Animator, GlobalTransform, MeshRenderer};

    let resources = std::path::Path::new("../../../projects/XGame/Resources");
    if !resources.join("Fox.gltf").exists() {
        eprintln!("skip: 没有 Fox.gltf");
        return;
    }
    let dir = std::env::temp_dir().join(format!(
        "xgc_player_root_motion_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["Fox.gltf", "Fox.gltf.meta", "Fox.bin", "Texture.png"] {
        std::fs::copy(resources.join(name), dir.join(name)).unwrap();
    }
    let mut world = World::new();
    world.spawn((
        Transform::default(),
        GlobalTransform::default(),
        MeshRenderer {
            model: "guid://247e6655b676415d6c77cb91ceb3281b".to_string(),
        },
        Animator {
            clip: "Walk".to_string(),
            autoplay: true,
            root_motion: "(node:\"b_Hip_01\",axes:(true,false,true))".to_string(),
            ..Animator::default()
        },
    ));
    let cooked = package(&dir, &world, &["Fox.gltf"]);
    let stats = run_headless(&cooked, 10, None, NativePluginTrust::default()).unwrap();

    // 同一份世界用「显式建表 + 每帧 apply_root_motion」跑同样帧数，应当逐位同哈希。
    let mut expected = World::new();
    expected.restore_world_data(&world.world_data()).unwrap();
    let root_motion = {
        let catalog = xgc_asset::scan(&dir).unwrap();
        let mut meshes = MeshCache::with_catalog(&dir, catalog);
        meshes.root_motion_library(&expected)
    };
    assert_eq!(root_motion.len(), 1);
    let mut simulation = Simulation::new(expected);
    for _ in 0..10 {
        simulation.step(Vec::new()).unwrap();
        apply_root_motion(simulation.world_mut(), 1.0 / 60.0, &root_motion);
    }
    assert_eq!(
        stats.state_hash,
        simulation.world().state_hash(),
        "player 宿主必须和显式流程逐位一致（漏接根运动时这里会分叉）"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn selects_a_named_scene_from_the_project_manifest() {
    let dir = std::env::temp_dir().join(format!(
        "xgc_player_project_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("Shared/Scripts")).unwrap();
    std::fs::write(
        dir.join("Shared/Scripts/move.lua"),
        "function update(ctx)\n  local p = entity_pos(ctx, self_id(ctx))\n  set_pos(ctx, p.x + 1.0, p.y, p.z)\nend\n",
    )
    .unwrap();
    let mut world = World::new();
    world.spawn((
        Transform::default(),
        Script {
            paths: vec!["Scripts/move.lua".into()],
        },
    ));
    xgc_store::save_world(&dir.join("scenes/main.json"), &world.world_data()).unwrap();
    let mut extra = World::new();
    extra.spawn((Transform::default(),));
    extra.spawn((Transform::default(),));
    xgc_store::save_world(&dir.join("scenes/extra.json"), &extra.world_data()).unwrap();
    write_test_project(&dir, extra.next_entity_id().raw());

    let trust = NativePluginTrust::default();
    let stats = run_headless(&dir, 3, None, trust).unwrap();
    assert_eq!(stats.frames, 3);
    assert_eq!(stats.entities, 1);
    assert_eq!(stats.scripts, 1);

    let selected = run_headless(&dir, 3, Some("extra"), trust).expect("按文件名主干选场景");
    assert_eq!(selected.entities, 2);
    assert_eq!(selected.scripts, 0);

    let exact = run_headless(&dir, 3, Some("scenes/extra.json"), trust).unwrap();
    assert_eq!(exact.entities, 2);
    let logical = run_headless(&dir, 3, Some(r" Scenes\Extra.ron "), trust).unwrap();
    assert_eq!(logical, exact);
    let from_manifest = run_headless(&dir.join("project.xgc"), 3, None, trust).unwrap();
    assert_eq!(from_manifest, stats, "脚本和资源应从项目根加载");

    let missing = run_headless(&dir, 3, Some("nope"), trust).unwrap_err();
    assert!(missing.contains("没有场景"), "{missing}");

    let cooked = std::env::temp_dir().join(format!(
        "xgc_player_cooked_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&cooked).unwrap();
    xgc_store::save_world(&cooked.join("world.json"), &world.world_data()).unwrap();
    let cooked_scene = run_headless(&cooked, 1, Some("extra"), trust).unwrap_err();
    assert!(
        cooked_scene.contains("缺少 cooked 游戏包清单"),
        "{cooked_scene}"
    );
    std::fs::remove_dir_all(&cooked).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

fn write_test_project(dir: &Path, next_entity_id: u64) {
    use xgc_store::{save_project, ProjectContent, ProjectManifest};
    save_project(
        &dir.join("project.xgc"),
        &ProjectManifest {
            format_version: xgc_store::PROJECT_FORMAT_VERSION,
            native_plugins: Vec::new(),
            next_entity_id,
            name: "demo".to_string(),
            scene_catalog: xgc_store::SceneCatalog {
                entry_scene: "Scenes/Main.ron".into(),
                build_order: vec!["Scenes/Extra.ron".into()],
                files: vec![
                    xgc_store::SceneFile {
                        scene: "Scenes/Main.ron".into(),
                        world: "scenes/main.json".into(),
                    },
                    xgc_store::SceneFile {
                        scene: "Scenes/Extra.ron".into(),
                        world: "scenes/extra.json".into(),
                    },
                ],
            },
            content: ProjectContent {
                models: "Resources".to_string(),
                textures: "Resources".to_string(),
                audio: "Resources".to_string(),
                shaders: None,
                prefabs: "Prefabs".to_string(),
                scripts: "Scripts".to_string(),
            },
            search_paths: vec!["Shared".into()],
            input: None,
            render: Default::default(),
            quality: Default::default(),
            layers: Default::default(),
        },
    )
    .unwrap();
}

#[path = "../../xgc-sim/tests/support/mod.rs"]
mod allocations;

#[test]
fn startup_reuses_entity_storage_for_both_world_formats() {
    fn measure(count: usize) -> [u64; 2] {
        let root =
            std::env::temp_dir().join(format!("xgc_player_rows_{}_{}", std::process::id(), count));
        std::fs::create_dir(&root).unwrap();
        let mut world = World::new();
        for index in 0..count {
            world.spawn((Transform {
                position: [index as f32, 0.0, 0.0],
                ..Default::default()
            },));
        }
        let data = world.world_data();
        xgc_store::save_world(&root.join("scenes/main.json"), &data).unwrap();
        xgc_store::save_world(&root.join("scenes/extra.json"), &data).unwrap();
        write_test_project(&root, data.next_id);
        let cooked = package(&root, &world, &[]);
        let calls = [&root, &cooked].map(|path| {
            allocations::reset_counter();
            let stats = run_headless(path, 0, None, NativePluginTrust::default()).unwrap();
            let calls = allocations::snapshot().unwrap().0;
            assert_eq!(stats.entities, count);
            assert_eq!(stats.state_hash, world.state_hash());
            calls
        });
        std::fs::remove_dir_all(root).unwrap();
        calls
    }

    // 扣掉宿主固定开销。数值组件无需逐行分配组件表、字段表或字段名。
    let small = measure(64);
    let large = measure(4096);
    println!("startup allocations [JSON, XGCB] 64={small:?} 4096={large:?}");
    for (format, i) in [("JSON", 0), ("XGCB", 1)] {
        assert!(
            large[i] <= small[i] + 512,
            "{format}: {small:?} -> {large:?}"
        );
    }
}
