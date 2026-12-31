//! S6 离屏视口的设备计时，与窗口合成分开测量。

use std::time::{Duration, Instant};

use xgc_render::{GpuPassTiming, RenderStats};

use super::{measure, report, report_alloc, report_process_memory, EditorState, MESHES};
use xgc_render::{GpuContext, MeshCache, Renderer};

const VIEWPORT: [u32; 2] = [800, 450];
const SAMPLES: usize = 30;
const PASSES: [(&str, &str); 7] = [
    ("shadow_cascade_0", "xgc-shadow-pass"),
    ("shadow_cascade_1", "xgc-shadow-pass"),
    ("shadow_cascade_2", "xgc-shadow-pass"),
    ("shadow_cascade_3", "xgc-shadow-pass"),
    ("instanced", "xgc-instanced-pass"),
    ("msaa_resolve", "xgc-msaa-resolve-pass"),
    ("tone_map", "xgc-tone-map-pass"),
];

pub(super) fn benchmark_viewport(state: &EditorState, root: &std::path::Path) {
    let capture_gpu = std::env::var("XGC_S6_GPU_TIMESTAMPS").as_deref() == Ok("1");
    let mut context = if capture_gpu {
        GpuContext::headless_with_timestamps()
    } else {
        GpuContext::headless()
    }
    .expect("S6 视口需要实际 GPU 适配器与所选设备特性");
    let adapter = context.adapter_info();
    println!("s6 viewport_fingerprint={adapter:?}");
    println!(
        "s6 viewport_adapter={:?} backend={:?} device_type={:?} msaa={}",
        adapter.name,
        adapter.backend,
        adapter.device_type,
        context.scene_sample_count()
    );
    let [width, height] = VIEWPORT;
    let texture = context.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("s6-editor-viewport"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut renderer = Renderer::new(MeshCache::with_assets(state.asset_paths()));
    let manifest = state.project.as_ref().unwrap().manifest();
    if capture_gpu {
        assert_ne!(adapter.device_type, wgpu::DeviceType::Cpu);
        let quality = manifest.quality.resolve(context.scene_sample_count());
        assert_eq!(quality.msaa, 4, "沿用 S6 的 4× MSAA 视口");
        assert_eq!(quality.shadow_resolution, 2048);
        println!(
            "s6 viewport_gpu_adapter={adapter:?} resolved_msaa={} shadow_resolution={} timestamp_period_ns={}",
            quality.msaa,
            quality.shadow_resolution,
            context.queue().get_timestamp_period()
        );
    }
    renderer.apply_project_settings(&context, manifest.render, manifest.quality);
    let render = |renderer: &mut Renderer, context: &GpuContext| {
        renderer
            .render_selected(context, &texture, state.world(), state.selected())
            .unwrap()
    };
    let check = |stats: &RenderStats| {
        assert_eq!(stats.draws, MESHES);
        assert!(stats.draw_calls > 0 && stats.passes >= 2, "{stats:?}");
        if capture_gpu {
            assert_eq!(
                *stats,
                RenderStats {
                    draws: MESHES,
                    draw_calls: 1,
                    passes: 2,
                    directional_shadow_passes: 4,
                    directional_shadow_draw_calls: 4,
                    ..RenderStats::default()
                }
            );
        }
    };
    let stats = render(&mut renderer, &context);
    check(&stats);
    let pixels = context.read_texture_rgba8(&texture, width, height).unwrap();
    let background = &pixels[..4];
    let covered_pixels = pixels.chunks_exact(4).filter(|p| *p != background).count();
    assert!(
        covered_pixels >= MESHES,
        "视口几何覆盖像素过少：{covered_pixels}"
    );
    println!(
        "s6 viewport={}x{} covered_pixels={covered_pixels} stats={stats:?}",
        width, height
    );
    let control_pixels = capture_gpu.then_some(pixels);
    for _ in 0..3 {
        check(&render(&mut renderer, &context));
        let _ = context.device().poll(wgpu::Maintain::Wait);
    }
    let mut submit_times = Vec::with_capacity(SAMPLES);
    let mut completion_times = Vec::with_capacity(SAMPLES);
    if capture_gpu {
        context
            .begin_pass_timings((SAMPLES * PASSES.len()).try_into().unwrap())
            .unwrap();
    }
    for _ in 0..SAMPLES {
        let start = Instant::now();
        let stats = render(&mut renderer, &context);
        submit_times.push(start.elapsed());
        let _ = context.device().poll(wgpu::Maintain::Wait);
        completion_times.push(start.elapsed());
        check(&stats);
    }
    if let Some(control_pixels) = control_pixels {
        // 落在整批计量之后的查询解析和像素回读不会计入单帧。
        let timings = context.finish_pass_timings().unwrap();
        let pixels = context.read_texture_rgba8(&texture, width, height).unwrap();
        assert!(pixels == control_pixels, "启用时间戳后离屏 RGBA 字节变化");
        report("viewport_timestamped_cpu_submit", &submit_times);
        report(
            "viewport_timestamped_submit_through_queue_completion_wall",
            &completion_times,
        );
        report_gpu_passes(&timings);
        // 只在计时结束后写出，供外层逐字节比较不同进程的整张视口。
        std::fs::write(root.join("viewport.rgba8"), &pixels).unwrap();
        println!(
            "s6 viewport_gpu_timestamp=measured capture_off_on_rgba_equal_bytes={} editor_compositor=unmeasured native_surface=unmeasured",
            pixels.len()
        );
    } else {
        report("viewport_cpu_submit", &submit_times);
        report(
            "viewport_submit_through_queue_completion_wall",
            &completion_times,
        );
        println!("s6 viewport_gpu_timestamp=disabled editor_compositor=unmeasured native_surface=unmeasured");
    }
    let (stats, tracked) = measure(true, || render(&mut renderer, &context));
    check(&stats);
    let _ = context.device().poll(wgpu::Maintain::Wait);
    report_alloc("viewport_cpu_submit", tracked);
    report_process_memory("after_viewport");
}

fn report_gpu_passes(timings: &[GpuPassTiming]) {
    assert_eq!(timings.len(), SAMPLES * PASSES.len());
    let mut passes: [Vec<Duration>; PASSES.len()] =
        std::array::from_fn(|_| Vec::with_capacity(SAMPLES));
    let mut sums = Vec::with_capacity(SAMPLES);
    let mut spans = Vec::with_capacity(SAMPLES);
    let mut offsets: Vec<[u128; PASSES.len()]> = Vec::with_capacity(SAMPLES);
    for frame in timings.chunks_exact(PASSES.len()) {
        let mut sum = Duration::ZERO;
        for ((timing, (_, label)), durations) in frame.iter().zip(PASSES).zip(&mut passes) {
            assert_eq!(timing.label, label);
            let elapsed = timing.end - timing.start;
            durations.push(elapsed);
            sum += elapsed;
        }
        assert!(!sum.is_zero(), "S6 GPU 时间戳应覆盖实际工作");
        sums.push(sum);
        // GPU 可以重叠不同 pass，帧包络按端点计算。
        let first = frame.iter().map(|timing| timing.start).min().unwrap();
        let last = frame.iter().map(|timing| timing.end).max().unwrap();
        spans.push(last - first);
        // 只保存帧内相对起点，与各通道时长一起还原重叠区间。
        offsets.push(std::array::from_fn(|i| (frame[i].start - first).as_nanos()));
    }
    println!("s6 viewport_gpu_offsets_ns={offsets:?}");
    for ((name, _), durations) in PASSES.into_iter().zip(passes) {
        report(&format!("viewport_gpu_{name}"), &durations);
    }
    report("viewport_gpu_pass_sum", &sums);
    report("viewport_gpu_first_begin_to_last_end", &spans);
}
