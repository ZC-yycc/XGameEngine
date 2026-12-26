//! S1 Static City 基线。Release 下串行单独运行，预算见框架设计 §13.2。
//! `cargo test -p xgc-render --release --test static_city -- --ignored --nocapture --test-threads=1`
//! 默认 200,000 实例，设置 `XGC_S1_INSTANCES=50000` 运行 M2 档。
//! `XGC_S1_GPU_TIMESTAMPS=1` 另测实际设备的各 pass 时间。

#[path = "static_city/gpu_timings.rs"]
mod gpu_timings;
#[path = "static_city/scene_bounds_probe.rs"]
mod scene_bounds_probe;

#[path = "static_city/fixture.rs"]
mod fixture;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fs;
use std::hint::black_box;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use xgc_render::{build_draw_list, GpuContext};

use fixture::{
    assert_cascades, assert_frame, assert_world, image_hash, target, City, Workload, CSM_CASCADES,
    HEIGHT, PACKED_LIGHT_LIMIT, POINT_LIGHTS, WIDTH,
};

const DEFAULT_WARMUP: usize = 3;
const DEFAULT_SAMPLES: usize = 20;
const ALLOCATION_SAMPLES: usize = 3;

thread_local! {
    static ALLOCATIONS: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

struct CountingAllocator;

fn count(pointer: *mut u8, bytes: usize) -> *mut u8 {
    if !pointer.is_null() {
        let _ = ALLOCATIONS.try_with(|active| {
            if let Some((calls, total)) = active.get() {
                active.set(Some((calls + 1, total + bytes as u64)));
            }
        });
    }
    pointer
}

// SAFETY: 原封转发指针与布局给 System。计数使用线程本地 Cell，不分配或解引用指针。
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(unsafe { System.alloc(layout) }, layout.size())
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(unsafe { System.alloc_zeroed(layout) }, layout.size())
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(unsafe { System.realloc(pointer, layout, size) }, size)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn sample_count(name: &str, default: usize) -> usize {
    match std::env::var(name) {
        Ok(raw) => raw
            .parse::<usize>()
            .ok()
            .filter(|count| *count > 0)
            .unwrap_or_else(|| panic!("{name} 必须为正整数")),
        Err(std::env::VarError::NotPresent) => default,
        Err(error) => panic!("读取 {name} 失败：{error}"),
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn distribution(samples: &[Duration]) -> Value {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let rank = |percentile: usize| ms(sorted[(sorted.len() * percentile).div_ceil(100) - 1]);
    json!({ "p50": rank(50), "p95": rank(95), "p99": rank(99),
        "min": ms(sorted[0]), "max": rank(100),
        "samples": samples.iter().copied().map(ms).collect::<Vec<_>>() })
}

#[cfg(windows)]
fn peak_working_set() -> Option<u64> {
    // 进程峰值包含渲染及驱动的宿主内存，不代表设备显存。查询放在采样以外。
    let query = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &query])
        .output()
        .ok()?;
    if !output.status.success() {
        eprintln!(
            "读取峰值工作集失败：{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return None;
    }
    std::str::from_utf8(&output.stdout)
        .ok()?
        .trim()
        .parse()
        .ok()
}

#[cfg(not(windows))]
fn peak_working_set() -> Option<u64> {
    None
}

#[test]
fn repeated_model_and_material_names_do_not_allocate_per_instance() {
    use xgc_world::{GlobalTransform, Material, MeshRenderer, World};
    let mut world = World::new();
    for i in 0..4096 {
        world.spawn((
            GlobalTransform::default(),
            MeshRenderer {
                model: format!("mesh-{}", i % 3),
            },
            Material {
                asset: format!("asset-{}.mat", i % 8),
                ..Default::default()
            },
        ));
    }
    ALLOCATIONS.set(Some((0, 0)));
    let list = build_draw_list(&world);
    let (calls, bytes) = ALLOCATIONS.take().unwrap();
    drop(world);
    assert_eq!(list.len(), 4096);
    for (i, item) in list.items.iter().enumerate() {
        assert_eq!(item.model.as_bytes(), format!("mesh-{}", i % 3).as_bytes());
        assert_eq!(
            item.material_asset.as_bytes(),
            format!("asset-{}.mat", i % 8).as_bytes()
        );
    }
    println!("S1_NAMES calls={calls} bytes={bytes}");
    assert!(calls < 128, "重复的资源路径分配了 {calls} 次");
}

#[test]
#[ignore = "S1 Release 中档基线需要独占 CPU / GPU"]
fn static_city() {
    if cfg!(debug_assertions) {
        panic!("S1 基线须使用 --release");
    }
    let workload = Workload::from_env();
    let instances = workload.instances;
    let warmup = sample_count("XGC_S1_WARMUP", DEFAULT_WARMUP);
    let samples = sample_count("XGC_S1_SAMPLES", DEFAULT_SAMPLES);
    let city = City::write_assets(workload.assets_subdir);
    let start = Instant::now();
    let mut world = city.world(&workload);
    let fixture_build = start.elapsed();
    assert_world(&world, instances);
    let before_hash = world.state_hash();
    assert_ne!(before_hash, 0);

    let start = Instant::now();
    let capture_gpu = std::env::var_os("XGC_S1_GPU_TIMESTAMPS").is_some();
    let mut context = if capture_gpu {
        GpuContext::headless_with_timestamps()
    } else {
        GpuContext::headless()
    }
    .expect("S1 需要可用的 wgpu 设备与所选特性");
    let device_init = start.elapsed();
    let adapter = context.adapter_info().clone();
    assert_ne!(
        adapter.device_type,
        wgpu::DeviceType::Cpu,
        "S1 须使用真实 GPU"
    );
    let target = target(&context).into_texture().unwrap();
    assert_eq!((target.width(), target.height()), (WIDTH, HEIGHT));
    let (mut renderer, resolved) = city.renderer(&context);
    println!("S1 adapter={adapter:?} device_features={:?} warmup={warmup} samples={samples} fixture_build_ms={:.3}",
        context.device().features(), ms(fixture_build));

    let start = Instant::now();
    ALLOCATIONS.set(Some((0, 0)));
    let cold = renderer.render(&context, &target, &world).unwrap();
    let cold_render = start.elapsed();
    let (cold_calls, cold_bytes) = ALLOCATIONS.take().unwrap();
    context.device().poll(wgpu::Maintain::Wait);
    let cold_complete = start.elapsed();
    assert_frame(cold, instances);
    assert_cascades(cold, instances);
    assert_eq!(renderer.meshes().len(), 1);
    assert_eq!(renderer.gpu_mesh_count(), 1);
    println!(
        "S1 cold_cpu_render_ms={:.3} cold_queue_complete_ms={:.3}",
        ms(cold_render),
        ms(cold_complete)
    );
    for _ in 1..warmup {
        assert_frame(
            renderer.render(&context, &target, &world).unwrap(),
            instances,
        );
        context.device().poll(wgpu::Maintain::Wait);
    }

    let mut render_cpu = Vec::with_capacity(samples);
    let mut submit_wait = Vec::with_capacity(samples);
    let mut queue_complete = Vec::with_capacity(samples);
    for _ in 0..samples {
        // 上一帧已完成：分开记入口到返回、返回到完成和整段墙钟。
        let start = Instant::now();
        let stats = renderer.render(&context, &target, &world).unwrap();
        let submitted = Instant::now();
        context.device().poll(wgpu::Maintain::Wait);
        let completed = Instant::now();
        render_cpu.push(submitted - start);
        submit_wait.push(completed - submitted);
        queue_complete.push(completed - start);
        assert_frame(stats, instances);
    }

    let mut extraction_cpu = Vec::with_capacity(samples);
    for _ in 0..samples {
        // 与帧入口共用抽取实现。独立计数不含相机入口、材质解析或 DrawList 析构。
        let start = Instant::now();
        let draw_list = black_box(build_draw_list(&world));
        extraction_cpu.push(start.elapsed());
        assert_eq!(draw_list.len(), instances);
    }
    let material_counts = city.assert_extraction(&build_draw_list(&world), instances);
    let asset_cache_fill = city.assert_assets();

    let mut allocations = Vec::with_capacity(ALLOCATION_SAMPLES);
    for _ in 0..ALLOCATION_SAMPLES {
        ALLOCATIONS.set(Some((0, 0)));
        let stats = renderer.render(&context, &target, &world).unwrap();
        let (calls, bytes) = ALLOCATIONS.take().unwrap();
        allocations.push(json!({ "calls": calls, "bytes": bytes }));
        assert_frame(stats, instances);
        context.device().poll(wgpu::Maintain::Wait);
    }
    let rss = peak_working_set();

    // 分开读回，确保实际输出稳定、实际消费了方向阴影与点光。截图不进入帧计量。
    let pixels = || context.read_texture_rgba8(&target, WIDTH, HEIGHT).unwrap();
    let lit = pixels();
    assert_eq!(lit.len(), (WIDTH * HEIGHT * 4) as usize);
    if let Some(path) = std::env::var_os("XGC_S1_RGBA8_OUT") {
        fs::write(path, &lit).expect("写 S1 同机 RGBA8 对照失败");
    }
    assert_frame(
        renderer.render(&context, &target, &world).unwrap(),
        instances,
    );
    assert!(lit == pixels(), "静态场景连续两帧输出必须相同");
    let original_env = world.environment().clone();
    let mut without_ninth = original_env.clone();
    without_ninth.lights.truncate(PACKED_LIGHT_LIMIT);
    world.set_environment(without_ninth);
    assert_frame(
        renderer.render(&context, &target, &world).unwrap(),
        instances,
    );
    assert!(lit == pixels(), "第九盏灯应在当前光源缓冲上限之外");
    let mut no_shadow = original_env.clone();
    no_shadow.lights[0].casts_shadow = false;
    world.set_environment(no_shadow);
    assert_frame(
        renderer.render(&context, &target, &world).unwrap(),
        instances,
    );
    let shadow_changed_pixels = lit
        .chunks_exact(4)
        .zip(pixels().chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(shadow_changed_pixels > 0, "关闭方向光阴影必须改变输出");
    let mut without_points = original_env.clone();
    without_points.lights.truncate(1);
    world.set_environment(without_points);
    assert_frame(
        renderer.render(&context, &target, &world).unwrap(),
        instances,
    );
    let point_changed_pixels = lit
        .chunks_exact(4)
        .zip(pixels().chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(point_changed_pixels > 0, "移除点光必须改变输出");
    world.set_environment(original_env);
    assert_eq!(world.state_hash(), before_hash);
    assert_world(&world, instances);
    let mut missing = vec![
        "exclusive CPU submit",
        "peak VRAM",
        "disk scene deserialize and full project load",
        "ninth light slot",
    ];
    let gpu_timings = if capture_gpu {
        let timings = gpu_timings::measure(
            &mut context,
            &mut renderer,
            &target,
            &world,
            samples,
            resolved.msaa,
        );
        let captured = context.read_texture_rgba8(&target, WIDTH, HEIGHT).unwrap();
        assert!(lit == captured, "开启时间戳后画面必须逐字节一致");
        Some(timings)
    } else {
        missing.push("GPU frame and per-pass timestamps");
        None
    };

    let result = json!({
        "workload": { "instances": instances, "material_counts": material_counts,
            "resolution": [WIDTH, HEIGHT], "msaa": resolved.msaa,
            "authored_directional": 1, "authored_points": POINT_LIGHTS,
            "packed_directional_from_source": 1, "packed_points_from_source": PACKED_LIGHT_LIMIT - 1,
            "csm_cascades": cold.directional_shadow_passes, "csm_resolution": resolved.shadow_resolution },
        "adapter": { "name": adapter.name, "backend": format!("{:?}", adapter.backend),
            "device_type": format!("{:?}", adapter.device_type), "driver": adapter.driver,
            "driver_info": adapter.driver_info },
        "warmup": warmup, "samples": samples,
        "ms": { "cpu_draw_list_extract": distribution(&extraction_cpu),
            "cpu_renderer_entry_through_submit": distribution(&render_cpu),
            "host_post_submit_queue_wait": distribution(&submit_wait),
            "host_frame_start_to_queue_complete": distribution(&queue_complete),
            "fixture_world_build": ms(fixture_build), "device_init": ms(device_init),
            "mesh_and_material_cache_fill_with_warm_filesystem": ms(asset_cache_fill),
            "cold_renderer_entry_through_submit": ms(cold_render),
            "cold_renderer_entry_through_queue_complete": ms(cold_complete) },
        "submitted_instances": { "main": instances - cold.culled_instances,
            "directional_total": instances * CSM_CASCADES - cold.culled_shadow_instances },
        "draw_calls": { "main_geometry": cold.draw_calls, "point_shadow": cold.point_shadow_draw_calls,
            "ui": cold.ui_draws, "directional_shadow": cold.directional_shadow_draw_calls,
            "tone_map_from_source": 1, "logical_passes": cold.passes },
        "memory": { "test_thread_allocation_samples": allocations,
            "cold_test_thread_allocations": { "calls": cold_calls, "bytes": cold_bytes },
            "process_peak_working_set_bytes_before_readback": rss, "peak_vram_bytes": null },
        "evidence": { "world_state_hash": format!("{before_hash:016x}"), "frame_rgba8_hash": image_hash(&lit),
            "shadow_changed_pixels": shadow_changed_pixels, "points_changed_pixels": point_changed_pixels,
            "identical_without_ninth_light": true },
        "gpu": gpu_timings,
        "missing": missing
    });
    println!("S1_RESULT {}", result);
}

#[test]
fn window_compositor_can_sample_and_check_the_s1_frame() {
    let Ok(gpu) = GpuContext::headless() else {
        return;
    };
    let viewport = target(&gpu).into_texture().unwrap();
    assert!(viewport.usage().contains(
        wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT
    ));
}
