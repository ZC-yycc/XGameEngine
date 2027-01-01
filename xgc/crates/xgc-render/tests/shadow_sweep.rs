//! 掠射光照向地面，相机偏航并沿视线往前走，地面和窄柱的投影依次穿过级间混合带。
use xgc_render::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage, ShadowSettings};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, SceneLight, World,
};

const W: u32 = 320;
const H: u32 = 180;

#[test]
fn rotating_view_crosses_shadow_splits_without_losing_ground_shadows() {
    let output = std::env::var_os("XGC_SHADOW_SWEEP").map(std::path::PathBuf::from);
    // 细分同一路线，每 13 帧经过原测试的一个姿态。保留原始相机矩阵供离线重投影。
    let track = std::env::var_os("XGC_SHADOW_TRACK").is_some();
    let half = if track { 156 } else { 12 };
    let mut poses = Vec::new();
    let mut blocks = Vec::new();
    let Ok(gpu) = GpuContext::headless() else {
        assert!(output.is_none(), "显式采集必须有 GPU");
        return;
    };
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "sweep",
            "rgba8unorm",
            W,
            H,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let mut world = World::new();
    let mut block = |position, scale| {
        blocks.push((position, scale));
        world.spawn((
            GlobalTransform {
                position,
                scale,
                ..Default::default()
            },
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            Material::default(),
        ));
    };
    block([0., -0.85, -4.], [16., 0.1, 14.]);
    for row in 0..8 {
        for col in 0..3 {
            block(
                [-2.15 + col as f32 * 1.55, -0.56, -1.9 - row as f32 * 0.56],
                [0.18, 0.48, 0.18],
            );
        }
    }
    let camera = world.spawn((
        GlobalTransform::default(),
        Camera {
            near: 1.,
            far: 6.,
            ..Default::default()
        },
    ));
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer.set_sample_count(1);
    renderer.set_shadow_settings(ShadowSettings {
        softness: 0.,
        cascade_blend: 0.25,
    });
    if let Some(dir) = &output {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("device.txt"), format!("{:?}", gpu.adapter_info())).unwrap();
    }
    let mut off = Vec::new();
    for size in [0, 512, 1024, 2048] {
        let mut sun = SceneLight::directional("sun", [1., -0.45, 0.], [1.; 3], 4.);
        sun.casts_shadow = size != 0;
        sun.shadow_resolution = size;
        world.set_environment(SceneEnvironment {
            ambient: [0.03; 3],
            lights: vec![sun],
        });
        for frame in 0..=2 * half {
            let t = (frame as f32 - half as f32) / half as f32;
            let (s, c) = (0.08 * t).sin_cos();
            let tr = world.get_mut::<GlobalTransform>(camera).unwrap();
            tr.position[2] = -0.75 * t;
            tr.rotation = [0., s, 0., c];
            if track {
                let matrix = xgc_render::camera_view_projection(&world, W, H).unwrap();
                if size == 0 {
                    poses.push(matrix);
                } else {
                    assert_eq!(poses[frame], matrix);
                }
            }
            let texture = target.as_texture().unwrap();
            let stats = renderer.render(&gpu, texture, &world).unwrap();
            assert_eq!(stats.draws, 25);
            assert_eq!(
                stats.directional_shadow_passes,
                if size == 0 { 0 } else { 4 }
            );
            let pixels = gpu.read_texture_rgba8(texture, W, H).unwrap();
            if let Some(dir) = &output {
                std::fs::write(dir.join(format!("{size}-{frame}.rgba")), &pixels).unwrap();
            }
            if size == 0 {
                if let Some(last) = off.last() {
                    assert!(*last != pixels);
                }
                off.push(pixels);
            } else {
                let dark = off[frame]
                    .chunks_exact(4)
                    .zip(pixels.chunks_exact(4))
                    .filter(|(a, b)| a[0].saturating_sub(b[0]) >= 12)
                    .count();
                assert!(
                    dark > 100,
                    "分辨率 {size} 相位 {frame} 只剩 {dark} 个明显变暗的像素"
                );
            }
        }
    }
    if let Some(dir) = output.filter(|_| track) {
        std::fs::write(
            dir.join("track.json"),
            serde_json::to_vec(&serde_json::json!({
                "width": W, "height": H, "boxes": blocks, "matrices": poses
            }))
            .unwrap(),
        )
        .unwrap();
    }
}
