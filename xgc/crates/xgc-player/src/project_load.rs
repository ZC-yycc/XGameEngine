//! 统一独立播放器的磁盘首帧计时边界，防止某个夹具漏掉恢复、配置或 GPU 排队。
use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::wgpu;
use serde_json::{json, Value};
use xgc_host::ScriptedRunner;
use xgc_render::{GpuContext, GpuResource, RenderQuality, RenderStats, Renderer, ResolvedQuality};
use xgc_store::{
    save_project, save_world, ProjectContent, ProjectManifest, SceneCatalog, PROJECT_FORMAT_VERSION,
};
use xgc_world::World;

use super::{load_scene, NativePluginTrust, PlayingScene, SceneSource};

pub(super) fn save_fixture(
    root: &Path,
    name: &str,
    scene: &str,
    world: &World,
    quality: RenderQuality,
    search_paths: Vec<String>,
) -> ProjectManifest {
    let manifest = ProjectManifest {
        format_version: PROJECT_FORMAT_VERSION,
        game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
        next_entity_id: world.next_entity_id().raw(),
        name: name.into(),
        scene_catalog: SceneCatalog::from_world_paths(scene, [scene]),
        content: ProjectContent {
            models: "Models".into(),
            textures: "Textures".into(),
            audio: "Audio".into(),
            shaders: None,
            prefabs: "Prefabs".into(),
            scripts: "Scripts".into(),
        },
        quality,
        search_paths,
        input: None,
        render: Default::default(),
        layers: Default::default(),
        native_plugins: vec![],
    };
    assert!(!root.join("project.xgc").exists());
    save_world(&root.join(scene), &world.world_data()).unwrap();
    save_project(&root.join("project.xgc"), &manifest).unwrap();
    manifest
}

pub(super) struct FirstFrame {
    pub runner: ScriptedRunner,
    pub quality: ResolvedQuality,
    pub stats: RenderStats,
    pub record: Value,
}

pub(super) fn first_frame(
    variable: &str,
    target: fn(&GpuContext) -> GpuResource,
    image_hash: fn(&[u8]) -> String,
) -> FirstFrame {
    if cfg!(debug_assertions) {
        panic!("冷加载须使用 --release");
    }
    let path = PathBuf::from(std::env::var_os(variable).expect("缺少项目路径"));
    // 设备与项目无关，按离屏口径单列。不预读项目目录，也不预建渲染管线。
    let boot = Instant::now();
    let gpu = GpuContext::headless().unwrap();
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let start = Instant::now();
    let loaded = load_scene(&path, None).unwrap();
    let decoded = Instant::now();
    let (settings, quality) = loaded.source.render_settings();
    let cooked = matches!(loaded.source, SceneSource::Cooked(_));
    let PlayingScene {
        mut runner, meshes, ..
    } = loaded
        .runner(
            NativePluginTrust::default(),
            true,
            xgc_store::DataScope::Automation,
        )
        .unwrap();
    let restored = Instant::now();
    drop(loaded);
    let ready = Instant::now();
    runner.step().unwrap();
    let stepped = Instant::now();
    let texture = target(&gpu).into_texture().unwrap();
    let mut renderer = Renderer::new(meshes);
    renderer.apply_project_settings(&gpu, settings, quality);
    let configured = Instant::now();
    let stats = renderer
        .render_game(&gpu, &texture, runner.world(), runner.game_text())
        .unwrap();
    let submitted = Instant::now();
    gpu.device().poll(wgpu::Maintain::Wait);
    let done = Instant::now();
    let pixels = gpu
        .read_texture_rgba8(&texture, texture.width(), texture.height())
        .unwrap();
    let captured = Instant::now();
    let resolved = quality.resolve(gpu.scene_sample_count());
    assert_eq!(renderer.meshes().len(), 1);
    let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
    FirstFrame {
        record: json!({
            // 计时结束后记录，便于 S1 和 S3 复核原生和发布包的实际启动顺序。
            "pid":std::process::id(), "finished_ns":std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos(),
            "cooked":cooked, "skin_meshes":renderer.gpu_skin_mesh_count(), "static_meshes":renderer.gpu_mesh_count(),
            "adapter":format!("{:?}", gpu.adapter_info()),
            "world":format!("{:016x}",runner.world().state_hash()),"rgba8":image_hash(&pixels),
            "ms":{
                "device":ms(boot,start),"read_decode":ms(start,decoded),"restore_host":ms(decoded,restored),
                "drop_document":ms(restored,ready),"load":ms(start,ready),"step":ms(ready,stepped),
                "configure":ms(stepped,configured),"render":ms(configured,submitted),"queue":ms(submitted,done),
                "to_first_frame":ms(start,done),"to_readback":ms(start,captured),"with_device":ms(boot,done)
            }
        }),
        runner,
        quality: resolved,
        stats,
    }
}
