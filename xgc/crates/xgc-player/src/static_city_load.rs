//! S1 的生成、打包和加载必须分进程，避免将已建世界或已载资产带入首帧。
#[path = "../../xgc-render/tests/static_city/fixture.rs"]
mod fixture;

use std::path::PathBuf;
use std::time::Instant;

use eframe::wgpu;
use fixture::{
    assert_cascades, assert_frame, assert_world, image_hash, target, City, Workload, HEIGHT, WIDTH,
};
use serde_json::json;
use xgc_render::{build_draw_list, GpuContext, QualityPreset, RenderQuality, Renderer};
use xgc_store::{
    save_project, save_world, ProjectContent, ProjectManifest, SceneCatalog, PROJECT_FORMAT_VERSION,
};

use super::{load_scene, NativePluginTrust, PlayingScene, SceneSource};

const SCENE: &str = "Scenes/city.json";

#[test]
#[ignore = "生成 S1 的磁盘原生项目和对照图像哈希"]
fn prepare() {
    let workload = Workload::from_env();
    let city = City::write_assets(workload.assets_subdir);
    let root = city.root.canonicalize().unwrap();
    let world = city.world(&workload);
    assert_world(&world, workload.instances);
    let materials = city.assert_extraction(&build_draw_list(&world), workload.instances);
    city.assert_assets();
    let manifest = ProjectManifest {
        format_version: PROJECT_FORMAT_VERSION,
        next_entity_id: world.next_entity_id().raw(),
        name: "S1".into(),
        scene_catalog: SceneCatalog::from_world_paths(SCENE, [SCENE]),
        content: ProjectContent {
            models: "Models".into(),
            textures: "Textures".into(),
            audio: "Audio".into(),
            shaders: None,
            prefabs: "Prefabs".into(),
            scripts: "Scripts".into(),
        },
        quality: RenderQuality {
            preset: Some(QualityPreset::Medium),
            ..Default::default()
        },
        search_paths: vec![],
        input: None,
        render: Default::default(),
        layers: Default::default(),
        native_plugins: vec![],
    };
    assert!(!root.join("project.xgc").exists());
    save_world(&root.join(SCENE), &world.world_data()).unwrap();
    save_project(&root.join("project.xgc"), &manifest).unwrap();
    let gpu = GpuContext::headless().unwrap();
    let texture = target(&gpu).into_texture().unwrap();
    let (mut renderer, resolved) = city.renderer(&gpu);
    assert_eq!(manifest.quality.resolve(gpu.scene_sample_count()), resolved);
    renderer.render(&gpu, &texture, &world).unwrap();
    let pixels = gpu.read_texture_rgba8(&texture, WIDTH, HEIGHT).unwrap();
    println!(
        "S1_PROJECT {}",
        json!({
            "root":root,"instances":workload.instances,"materials":materials,
            "points":fixture::POINT_LIGHTS,"packed_points":fixture::PACKED_LIGHT_LIMIT-1,
            "world":format!("{:016x}", world.state_hash()),"rgba8":image_hash(&pixels),
            "json_bytes":root.join(SCENE).metadata().unwrap().len(),
        })
    );
}

#[test]
#[ignore = "独立 Release 进程，XGC_S1_PROJECT 指向原生项目或发布包"]
fn cold() {
    if cfg!(debug_assertions) {
        panic!("冷加载须使用 --release");
    }
    let path = PathBuf::from(std::env::var_os("XGC_S1_PROJECT").expect("缺少项目路径"));
    let count = Workload::from_env().instances;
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
    } = loaded.runner(NativePluginTrust::default(), true).unwrap();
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
        .render_game(&gpu, &texture, runner.world())
        .unwrap();
    let submitted = Instant::now();
    gpu.device().poll(wgpu::Maintain::Wait);
    let done = Instant::now();
    let pixels = gpu.read_texture_rgba8(&texture, WIDTH, HEIGHT).unwrap();
    let captured = Instant::now();
    let resolved = quality.resolve(gpu.scene_sample_count());
    assert_eq!(resolved.msaa, 4);
    assert_eq!(resolved.shadow_resolution, 2048);
    assert_world(runner.world(), count);
    assert_frame(stats, count);
    assert_cascades(stats, count);
    assert_eq!(renderer.meshes().len(), 1);
    assert_eq!(renderer.gpu_mesh_count(), 1);
    let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
    println!(
        "S1_COLD {}",
        json!({
            "instances":count, "cooked":cooked,
            "adapter":format!("{:?}", gpu.adapter_info()),
            "world":format!("{:016x}",runner.world().state_hash()),"rgba8":image_hash(&pixels),
            "main":count-stats.culled_instances, "shadow":count*fixture::CSM_CASCADES-stats.culled_shadow_instances,
            "ms":{
                "device":ms(boot,start),"read_decode":ms(start,decoded),"restore_host":ms(decoded,restored),
                "drop_document":ms(restored,ready),"load":ms(start,ready),"step":ms(ready,stepped),
                "configure":ms(stepped,configured),"render":ms(configured,submitted),"queue":ms(submitted,done),
                "to_first_frame":ms(start,done),"to_readback":ms(start,captured),"with_device":ms(boot,done)
            }
        })
    );
}
