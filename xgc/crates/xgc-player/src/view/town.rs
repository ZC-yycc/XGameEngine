//! 每步完整执行一次游戏绘制并等待 GPU，分开记录模拟、CPU 提交和队列排空。截图在计时之外。
use super::*;
use serde_json::json;
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "跨区实测使用原生或搬迁后的游戏包，需独占显卡"]
fn travel() {
    if cfg!(debug_assertions) {
        panic!("须用 Release");
    }
    let root = PathBuf::from(std::env::var_os("XGC_TOWN").unwrap());
    let output = PathBuf::from(std::env::var_os("XGC_IMAGES").unwrap());
    std::fs::create_dir(&output).unwrap();
    let frames = std::env::var("XGC_STEPS").map_or(1249, |v| v.parse::<usize>().unwrap());
    assert!((1..=1249).contains(&frames));
    let gpu = GpuContext::headless().unwrap();
    let info = gpu.adapter_info();
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    let adapter = json!([info.name, info.driver_info, format!("{:?}", info.backend)]);
    let start = Instant::now();
    let loaded = crate::load_scene(&root, None).unwrap();
    let settings = loaded.source.render_settings();
    let player = loaded
        .runner(
            crate::NativePluginTrust::default(),
            false,
            xgc_store::DataScope::Automation,
        )
        .unwrap();
    drop(loaded);
    let mut runner = player.runner;
    let renderer = Renderer::for_game(player.meshes, runner.world(), settings);
    let mut view = SceneView::new(gpu, renderer, settings);
    let load = start.elapsed().as_nanos() as u64;
    let mut rows = Vec::with_capacity(frames);
    let mut surfaces = vec![];
    let mut travel = vec![];
    let mut trace = std::env::var_os("XGC_BATCH_TRACE").map(|_| BatchTrace::default());
    let mut count = 0;
    let mut old = 0;
    for n in 1..=frames {
        let begin = Instant::now();
        runner.step().unwrap();
        let simulated = Instant::now();
        let render = &mut view.renderer;
        let stats = render_to(render, &view.context, &view.texture, &runner).unwrap();
        let submit = Instant::now();
        view.context.device().poll(wgpu::Maintain::Wait);
        let end = Instant::now();
        let ns = |a: Instant, b: Instant| (b - a).as_nanos() as u64;
        rows.push([ns(begin, simulated), ns(simulated, submit), ns(submit, end)]);
        let world = runner.world();
        assert_eq!(world.len(), 1153);
        let origin = world.origin();
        if let Some(trace) = &mut trace {
            trace.record(world, render, stats);
        }
        if render.surface_installations() != count || render.project_texture_bytes() != old {
            count = render.surface_installations();
            surfaces.push(json!([
                n,
                count,
                render.material_update_stats(),
                render.project_texture_bytes()
            ]));
        }
        if matches!(
            n,
            1 | 25 | 41 | 80 | 209 | 273 | 481 | 561 | 769 | 897 | 1105 | 1249
        ) {
            let rgba = view
                .context
                .read_texture_rgba8(&view.texture, view.texture.width(), view.texture.height())
                .unwrap();
            let hash = xgc_asset::content_digest(&rgba);
            write_png(
                &view.context,
                &view.texture,
                &output.join(format!("{n}.png")),
            )
            .unwrap();
            travel.push(json!([
                n,
                origin.x,
                origin.z,
                world.state_hash(),
                hash,
                render.meshes().len(),
                render.gpu_mesh_count(),
                render.meshes().bytes(),
                stats.draws,
                stats.draw_calls,
                stats.directional_shadow_passes,
                stats.directional_shadow_draw_calls
            ]));
        }
        if n == 1 || n == 25 {
            assert!(stats.directional_shadow_passes > 0);
            assert!(render.project_texture_bytes() > old);
            old = render.project_texture_bytes();
        }
    }
    let stream = runner.cell_stream().unwrap();
    let stats = stream.stats();
    if frames == 1249 {
        assert_eq!(stats.jobs, 243);
        assert_eq!(surfaces.len(), 2);
        assert_eq!(travel[0][4], travel.last().unwrap()[4]);
    }
    let mut record = json!({"adapter":adapter,"load_ns":load,"cells":stats,"surfaces":surfaces,"travel":travel,"rows":rows});
    record["sky_builds"] = json!(view.renderer.sky_pipeline_creations());
    if let Some(trace) = trace {
        record["batches"] = json!(trace.rows);
    }
    std::fs::write(
        output.join("run.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
}

// 只在单独的工作量核对中执行。比较行顺序、实体和变换位模式，不把探针计时当作性能实测。
type GlobalBits = (u64, [u32; 3], [u32; 4], [u32; 3]);

#[derive(Default)]
struct BatchTrace {
    versions: Vec<u64>,
    other: Vec<u64>,
    globals: Vec<GlobalBits>,
    rows: Vec<serde_json::Value>,
}

impl BatchTrace {
    fn record(
        &mut self,
        world: &xgc_world::World,
        renderer: &Renderer,
        stats: xgc_render::RenderStats,
    ) {
        use xgc_world::{GlobalTransform, MeshRenderer};
        let versions: Vec<_> = world.archetype_versions::<MeshRenderer>().collect();
        let other: Vec<_> = world.non_transform_versions::<MeshRenderer>().collect();
        let mut globals = Vec::with_capacity(stats.draws);
        world.for_each2_slice::<MeshRenderer, GlobalTransform>(|keys, _, values| {
            for (&key, value) in keys.iter().zip(values) {
                globals.push((
                    world.entity(key).unwrap().raw(),
                    value.position.map(f32::to_bits),
                    value.rotation.map(f32::to_bits),
                    value.scale.map(f32::to_bits),
                ));
            }
        });
        assert_eq!(globals.len(), stats.draws);
        let origin = world.origin();
        let (items, groups, casters, shadow_bytes) = renderer.last_batch_rebuilds();
        self.rows.push(json!([
            origin.x,
            origin.z,
            versions != self.versions,
            other != self.other,
            globals != self.globals,
            items,
            groups,
            casters,
            renderer.last_instance_upload_bytes(),
            shadow_bytes,
            stats.draws,
            stats.draw_calls,
            stats.culled_instances,
            stats.directional_shadow_passes,
            stats.directional_shadow_draw_calls,
            stats.culled_shadow_instances
        ]));
        self.versions = versions;
        self.other = other;
        self.globals = globals;
    }
}
