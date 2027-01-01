//! 无穷远天空应随朝向变化。原点切换和相机平移都不能引入视差。
use xgc_render::{
    look_at_rh, mul, perspective_rh_zo, GpuContext, MeshCache, Renderer, ResourceDesc,
    ResourceUsage, SceneView, SkySettings, TaaSettings,
};
use xgc_world::{SceneEnvironment, SceneLight, World, WorldCell};

#[test]
fn sky_does_not_follow_translation_across_cells() {
    let folder = std::env::var_os("XGC_SKY_TRAVEL").map(std::path::PathBuf::from);
    let Ok(gpu) = GpuContext::headless() else {
        assert!(folder.is_none(), "采集需要 GPU");
        return;
    };
    let size = 128;
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "sky-motion",
            "rgba8unorm-srgb",
            size,
            size,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let target = target.as_texture().unwrap();
    let start = WorldCell { x: 800, z: -800 };
    let mut routes = [0, 2, 128].map(|speed| {
        let mut world = World::new_in_cell(start);
        world.set_environment(SceneEnvironment {
            lights: vec![SceneLight::directional(
                "sun",
                [-0.22, -0.17, 1.],
                [1., 0.95, 0.8],
                1.,
            )],
            ambient: [0.; 3],
        });
        let views = [0., TaaSettings::default().history_weight].map(|history_weight| {
            let mut renderer = Renderer::new(MeshCache::new("."));
            renderer.set_sample_count(1);
            renderer.set_taa(TaaSettings {
                enabled: true,
                history_weight,
            });
            renderer.set_sky(SkySettings {
                enabled: true,
                intensity: 1.,
                zenith: [0.09, 0.26, 0.6],
                horizon: [0.62, 0.72, 0.88],
                ground: [0.15, 0.14, 0.13],
                sun_size: 1.25,
                sun_intensity: 12.,
            });
            renderer
        });
        (speed, world, views)
    });
    if let Some(dir) = &folder {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("device.txt"), format!("{:?}", gpu.adapter_info())).unwrap();
    }
    let projection = perspective_rh_zo(1., 1., 0.1, 1000.);
    let mut deltas = [[0_u64; 2]; 3];
    let mut mixed = 0;
    for frame in 0..if folder.is_some() { 300 } else { 12 } {
        let (s, c) = (0.12 * (frame as f32 * 0.04).sin()).sin_cos();
        let mut reference = [Vec::new(), Vec::new()];
        for (route, (speed, world, views)) in routes.iter_mut().enumerate() {
            let x = *speed * frame;
            world.rebase_coordinates(WorldCell {
                x: start.x + x / 128,
                ..start
            });
            let eye = [(x % 128) as f32, 0., 0.];
            let camera = look_at_rh(eye, [eye[0], s, -c], [0., 1., 0.]);
            for (mode, view) in views.iter_mut().enumerate() {
                let scene = SceneView::new(target, (mul(projection, camera), eye));
                view.render_view(&gpu, world, scene).unwrap();
                let bytes = gpu.read_texture_rgba8(target, size, size).unwrap();
                if let Some(dir) = &folder {
                    let file = format!("{frame}-{speed}-{mode}.rgba");
                    std::fs::write(dir.join(file), &bytes).unwrap();
                }
                if route == 0 {
                    reference[mode] = bytes;
                } else {
                    deltas[route][mode] += reference[mode]
                        .iter()
                        .zip(bytes)
                        .map(|(&a, b)| u64::from(a.abs_diff(b)))
                        .sum::<u64>();
                }
            }
        }
        mixed += usize::from(reference[0] != reference[1]);
    }
    eprintln!("天空逐通道绝对差合计 {deltas:?}，历史参与帧 {mixed}");
    assert!(mixed >= 8);
    assert_eq!(deltas, [[0; 2]; 3]);
}
