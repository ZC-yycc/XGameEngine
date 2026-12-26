//! 静态城实窗验收。只在明确运行此 Release 测试时创建窗口，未提供交换链或时间戳就失败。
//! 用与离屏版本相同的视口和四级阴影，额外计入 egui 原生纹理合成，FIFO 等待另列。
#![cfg(windows)]

#[path = "support/display.rs"]
mod display;
#[path = "../../xgc-render/tests/static_city/fixture.rs"]
mod fixture;

use std::time::Instant;

use display::{Display, Presentation};
use egui_wgpu::wgpu;
use fixture::{
    assert_cascades, assert_frame, assert_world, image_hash, City, Workload, HEIGHT, WIDTH,
};
use xgc_render::{build_draw_list, GpuContext, RenderStats};

const COMPOSE: &str = "xgc-s1-window-pass";
const PASSES: [&str; 8] = [
    "xgc-shadow-pass",
    "xgc-shadow-pass",
    "xgc-shadow-pass",
    "xgc-shadow-pass",
    "xgc-instanced-pass",
    "xgc-msaa-resolve-pass",
    "xgc-tone-map-pass",
    COMPOSE,
];
const WARMUP: usize = 100;
const FRAMES: usize = 240;

struct Frame {
    start: Instant,
    render_start: Instant,
    render_end: Instant,
    window: Presentation,
}

// 交换链的实际像素在 present 前读取。仅检查场景源纹理会漏掉黑窗、偏色或贴图没有铺满。
fn check_display(
    display: &mut Display,
    gpu: &GpuContext,
    viewport: &wgpu::Texture,
) -> (Vec<u8>, Vec<u8>) {
    display.pump();
    let scene = gpu.read_texture_rgba8(viewport, WIDTH, HEIGHT).unwrap();
    let mut output = Vec::new();
    display.present(gpu, viewport, None, Some(&mut output));
    assert_eq!(scene.len(), (WIDTH * HEIGHT * 4) as usize);
    assert_eq!(output.len(), scene.len());
    let max_diff = scene
        .chunks_exact(4)
        .zip(output.chunks_exact(4))
        .flat_map(|(a, b)| (0..3).map(move |c| a[c].abs_diff(b[c])))
        .max()
        .unwrap();
    println!(
        "S1_PIXELS scene={} window={} max_rgb_delta={max_diff}",
        image_hash(&scene),
        image_hash(&output)
    );
    // egui 在显示空间量化时可带抖动。与原视口逐通道对照，防止二次转色。
    assert!(
        max_diff <= 1,
        "交换链与源视口的颜色不一致，最大差 {max_diff}"
    );
    (scene, output)
}

fn inspect(stats: RenderStats, instances: usize) {
    assert_frame(stats, instances);
    assert_cascades(stats, instances);
}

#[test]
#[ignore = "S1 实窗需要 Windows 桌面和独占硬件 GPU"]
fn static_city_window() {
    if cfg!(debug_assertions) {
        panic!("窗口验收须使用 --release");
    }
    let workload = Workload::from_env();
    let count = workload.instances;
    let city = City::write_assets(workload.assets_subdir);
    let world = city.world(&workload);
    assert_world(&world, count);
    let hash = world.state_hash();
    let material_counts = city.assert_extraction(&build_draw_list(&world), count);
    let (mut display, mut gpu) = Display::open("XGC S1", COMPOSE, true);
    let adapter = gpu.adapter_info();
    assert!(matches!(
        adapter.device_type,
        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
    ));
    let target = fixture::target(&gpu).into_texture().unwrap();
    let (mut renderer, resolved) = city.renderer(&gpu);
    assert_eq!(resolved.msaa, 4);
    assert_eq!(resolved.shadow_resolution, 2048);
    println!("S1_WINDOW instances={count} world={hash:016x} materials={material_counts:?} points={} packed_points={} msaa={} shadow={} warmup={WARMUP} frames={FRAMES} fixed_hz=60 adapter={adapter:?}",
        fixture::POINT_LIGHTS,fixture::PACKED_LIGHT_LIMIT-1,resolved.msaa,resolved.shadow_resolution);
    let render = |renderer: &mut xgc_render::Renderer, gpu: &GpuContext| {
        renderer.render(gpu, &target, &world).unwrap()
    };
    // 先确认整个视口能显示，再预热。等待回读、首次资源创建和管线编译都不在采样段内。
    let first = render(&mut renderer, &gpu);
    inspect(first, count);
    let before = check_display(&mut display, &gpu, &target);
    println!(
        "S1_DRAWS main={} sun={} main_instances={} sun_instances={}",
        first.draw_calls,
        first.directional_shadow_draw_calls,
        count - first.culled_instances,
        count * fixture::CSM_CASCADES - first.culled_shadow_instances
    );
    let clock = Instant::now();
    for step in 0..WARMUP {
        display.start_frame(clock, step);
        let frame = display.acquire();
        inspect(render(&mut renderer, &gpu), count);
        display.present(&gpu, &target, Some(frame), None);
    }
    let mut frames = Vec::with_capacity(FRAMES);
    gpu.begin_pass_timings((PASSES.len() * FRAMES) as u32)
        .unwrap();
    let zero = clock + std::time::Duration::from_secs_f64(WARMUP as f64 / 60.0);
    for step in 0..FRAMES {
        let start = display.start_frame(zero, step);
        let ready = display.acquire();
        let render_start = Instant::now();
        let stats = render(&mut renderer, &gpu);
        let render_end = Instant::now();
        let window = display.present(&gpu, &target, Some(ready), None);
        inspect(stats, count);
        assert_eq!(stats.culled_instances, first.culled_instances);
        assert_eq!(stats.culled_shadow_instances, first.culled_shadow_instances);
        frames.push(Frame {
            start,
            render_start,
            render_end,
            window,
        });
    }
    let timings = gpu.finish_pass_timings().unwrap();
    assert_eq!(timings.len(), FRAMES * PASSES.len());
    let after = check_display(&mut display, &gpu, &target);
    assert!(before == after, "连续呈现前后的视口或窗口发生了变化");
    assert_eq!(world.state_hash(), hash);
    city.assert_assets();
    // 一次性写出帧边界和各段设备时间戳，避免控制台输出打乱 FIFO 节奏。
    for (i, (frame, passes)) in frames
        .iter()
        .zip(timings.chunks_exact(PASSES.len()))
        .enumerate()
    {
        let p = &frame.window;
        print!(
            "S1_FRAME {i} {} {} {} {} {} {} {}",
            (frame.start - zero).as_nanos(),
            p.acquire.as_nanos(),
            (frame.render_start - zero).as_nanos(),
            (frame.render_end - zero).as_nanos(),
            p.composite.as_nanos(),
            p.present.as_nanos(),
            (p.end - zero).as_nanos()
        );
        for (sample, label) in passes.iter().zip(PASSES) {
            assert_eq!(sample.label, label);
            assert!(sample.end > sample.start);
            print!(" {} {}", sample.start.as_nanos(), sample.end.as_nanos());
        }
        println!();
    }
}
