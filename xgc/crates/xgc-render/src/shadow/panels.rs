//! 三份常驻高细节刚体，逐帧旋转移动。分开记录方向光求盒、设备区间和整帧。
use crate::{GpuContext, Mesh, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use std::time::Instant;
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, SceneLight, World,
};

fn panel(n: u32) -> Mesh {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for y in 0..=n {
        for x in 0..=n {
            let u = x as f32 / n as f32;
            let v = y as f32 / n as f32;
            positions.push([
                2.6 * (u - 0.5),
                3.2 * (v - 0.5),
                0.18 * (u * 21.).cos() * (v * 18.).sin(),
            ]);
            if x < n && y < n {
                let a = y * (n + 1) + x;
                let b = a + n + 1;
                indices.extend([a, a + 1, b, b, a + 1, b + 1]);
            }
        }
    }
    Mesh::new(positions, indices)
}

#[test]
#[ignore = "需要独占 GPU、Release 和空的 XGC_PANEL_OUT 目录"]
fn measure_moving_panels() {
    if cfg!(debug_assertions) {
        panic!("请使用 Release");
    }
    let out = std::path::PathBuf::from(std::env::var_os("XGC_PANEL_OUT").unwrap());
    std::fs::create_dir(&out).unwrap();
    let mut gpu = GpuContext::headless_with_timestamps().unwrap();
    let info = gpu.adapter_info().clone();
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    let mut cache = MeshCache::new(".");
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        ambient: [0.08; 3],
        lights: vec![SceneLight {
            casts_shadow: true,
            shadow_resolution: 1024,
            ..SceneLight::directional("sun", [0.45, -0.26, -1.], [1.; 3], 2.)
        }],
    });
    world.spawn((
        GlobalTransform::default(),
        Camera {
            active: true,
            fov_y_deg: 60.,
            near: 0.25,
            far: 32.,
        },
    ));
    let mut bodies = Vec::new();
    let mut geometry = Vec::new();
    for (i, n) in [128, 256, 512].into_iter().enumerate() {
        let model = format!("panel-{n}");
        let mesh = panel(n);
        geometry.push([mesh.positions.len(), mesh.indices.len()]);
        assert!(cache.insert_prefetched(&model, mesh));
        bodies.push(world.spawn((
            GlobalTransform::default(),
            MeshRenderer { model },
            Material {
                base_color: [
                    [0.9, 0.2, 0.1, 1.],
                    [0.1, 0.6, 0.9, 1.],
                    [0.8, 0.6, 0.1, 1.],
                ][i],
                ..Default::default()
            },
        )));
    }
    let mut renderer = Renderer::new(cache);
    renderer.set_sample_count(1);
    let resource = gpu
        .create_resource(&ResourceDesc::texture2d(
            "panels",
            "rgba8unorm",
            1280,
            720,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let target = resource.as_texture().unwrap();
    let mut rows = Vec::with_capacity(100);
    for frame in 0..124 {
        if frame == 24 {
            gpu.begin_pass_timings(600).unwrap();
        }
        let start = Instant::now();
        for (i, &key) in bodies.iter().enumerate() {
            let pose = world.get_mut::<GlobalTransform>(key).unwrap();
            let time = frame as f32 * 0.035 + i as f32 * 0.4;
            pose.position = [
                (i as f32 - 1.) * 2.8,
                0.18 * time.cos(),
                -6. + 0.6 * time.sin(),
            ];
            let (s, c) = (0.3 * time.sin()).sin_cos();
            pose.rotation = [0., s, 0., c];
        }
        renderer.begin_cpu_markers();
        let stats = renderer.render(&gpu, target, &world).unwrap();
        let submitted = start.elapsed().as_nanos() as u64;
        gpu.device().poll(wgpu::Maintain::Wait);
        let wall = start.elapsed().as_nanos() as u64;
        renderer.end_cpu_markers();
        let markers = renderer.shadow_cpu_markers();
        assert_eq!((markers[0].0, markers[1].0), ("begin", "bounds"));
        let bounds = (markers[1].1 - markers[0].1).as_nanos() as u64;
        assert_eq!((stats.draws, stats.draw_calls), (3, 3));
        assert_eq!(stats.directional_shadow_passes, 4);
        assert_eq!(renderer.last_instance_upload_bytes(), 288);
        assert_eq!(renderer.last_batch_rebuilds().3, 192);
        if frame >= 24 {
            rows.push([
                bounds,
                submitted,
                wall,
                stats.directional_shadow_draw_calls as u64,
            ]);
        }
        if [23, 73, 123].contains(&frame) {
            let pixels = gpu.read_texture_rgba8(target, 1280, 720).unwrap();
            std::fs::write(out.join(format!("{frame}.rgba")), pixels).unwrap();
        }
    }
    let passes = gpu.finish_pass_timings().unwrap();
    assert_eq!(passes.len(), 600);
    let mut device_ns = Vec::new();
    for block in passes.chunks_exact(6) {
        assert!(block[..4].iter().all(|p| p.label == "xgc-shadow-pass"));
        assert_eq!(block[4].label, "xgc-instanced-pass");
        assert_eq!(block[5].label, "xgc-tone-map-pass");
        let a = block.iter().map(|p| p.start).min().unwrap();
        let b = block.iter().map(|p| p.end).max().unwrap();
        device_ns.push((b - a).as_nanos() as u64);
    }
    let report = serde_json::json!({"device": format!("{info:?}"), "geometry": geometry,
        "frames": rows, "device_ns": device_ns});
    std::fs::write(out.join("report.json"), report.to_string()).unwrap();
}
