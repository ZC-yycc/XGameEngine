//! M5 的 CPU 提交预算。用真机的完整离屏入口，队列完成和像素回读另算。

use std::time::Instant;
use xgc_render::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, Transform, World,
};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const COUNT: usize = 100_000;

fn camera(x: f32) -> GlobalTransform {
    GlobalTransform::from_local(&Transform {
        position: [x, 0.0, 150.0],
        ..Transform::default()
    })
}

#[test]
#[ignore = "独占真实 GPU，Release 下由 bench/gate.py --render-submit 调度"]
fn render_submit_100k() {
    assert!(!std::hint::black_box(cfg!(debug_assertions)));
    let mut world = World::new();
    let eye = world.spawn((
        camera(0.0),
        Camera {
            fov_y_deg: 60.0,
            near: 0.25,
            far: 250.0,
            active: true,
        },
    ));
    let mut environment = SceneEnvironment::default();
    for light in &mut environment.lights {
        light.casts_shadow = false;
    }
    world.set_environment(environment);
    // 两个极端机位下整个网格都在视锥内。每帧改相机列，实例列始终不动。
    for i in 0..COUNT {
        let x = i % 400;
        let y = i / 400;
        let transform = Transform {
            position: [(x as f32 - 199.5) * 0.5, (y as f32 - 124.5) * 0.5, 0.0],
            scale: [0.42; 3],
            ..Transform::default()
        };
        world.spawn((
            GlobalTransform::from_local(&transform),
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            Material {
                base_color: [
                    0.25 + (x % 8) as f32 * 0.1,
                    0.6,
                    0.2 + (y % 8) as f32 * 0.1,
                    1.0,
                ],
                ..Material::default()
            },
        ));
    }
    let context = GpuContext::headless().unwrap();
    let adapter = context.adapter_info();
    assert_ne!(adapter.device_type, wgpu::DeviceType::Cpu);
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "xgc-m5",
            "rgba8unorm-srgb",
            WIDTH,
            HEIGHT,
            vec![ResourceUsage::ColorAttachment, ResourceUsage::Sampled],
        ))
        .unwrap()
        .into_texture()
        .unwrap();
    let mut renderer = Renderer::new(MeshCache::new("."));
    let mut samples = Vec::with_capacity(9);
    let mut hashes = Vec::new();
    let mut last = Vec::new();
    for frame in 0..13 {
        *world.get_mut::<GlobalTransform>(eye).unwrap() = camera(frame as f32 - 6.0);
        let start = Instant::now();
        let stats = renderer.render(&context, &target, &world).unwrap();
        let elapsed = start.elapsed();
        context.device().poll(wgpu::Maintain::Wait);
        assert_eq!(stats.draws, COUNT);
        assert_eq!(stats.culled_instances, 0);
        assert_eq!(stats.draw_calls, 1);
        assert_eq!(stats.passes, 2); // 主场景一次，色调映射一次。
        assert_eq!(
            stats.directional_shadow_draw_calls + stats.point_shadow_draw_calls + stats.ui_draws,
            0
        );
        if frame >= 4 {
            assert_eq!(stats.env_map_passes, 0);
            samples.push(elapsed);
        }
        if matches!(frame, 4 | 12) {
            let pixels = context.read_texture_rgba8(&target, WIDTH, HEIGHT).unwrap();
            assert!(
                pixels
                    .chunks_exact(4)
                    .filter(|p| *p != &pixels[..4])
                    .count()
                    >= COUNT
            );
            hashes.push(pixels.iter().fold(0xcbf29ce484222325_u64, |h, b| {
                (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
            }));
            last = pixels;
        }
    }
    // 额外两帧不计时。复用实例缓冲时，剔除仍须随视锥变化，转回后数量和颜色都要恢复。
    *world.get_mut::<GlobalTransform>(eye).unwrap() = camera(400.0);
    let away = renderer.render(&context, &target, &world).unwrap();
    assert_eq!((away.culled_instances, away.draw_calls), (COUNT, 0));
    *world.get_mut::<GlobalTransform>(eye).unwrap() = camera(6.0);
    let back = renderer.render(&context, &target, &world).unwrap();
    assert_eq!(
        (back.draws, back.culled_instances, back.draw_calls),
        (COUNT, 0, 1)
    );
    assert!(context.read_texture_rgba8(&target, WIDTH, HEIGHT).unwrap() == last);
    assert_ne!(hashes[0], hashes[1], "移动相机必须改变输出");
    samples.sort_unstable();
    println!(
        "M5 render_submit_100k submitted={COUNT} culled=0 draws=2 pixels={:016x},{:016x} gpu={:?}/{:?}/{} median={:?} min={:?} max={:?} samples={samples:?}",
        hashes[0], hashes[1], adapter.backend, adapter.device_type, adapter.name, samples[4], samples[0], samples[8]
    );
}
