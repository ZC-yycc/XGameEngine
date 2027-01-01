//! 方向光阴影：投射体的阴影必须真的落到地面上，且 `casts_shadow=false` 时不出现。
//!
//! 判据用"开 / 关两帧逐像素比较"：既不用手算投影，也不依赖具体相机机位。

use std::sync::Mutex;

use xgc_render::{GpuContext, MeshCache, RenderStats, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{
    GlobalTransform, LightKind, Material, MeshRenderer, SceneEnvironment, SceneLight, World,
};

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn scene(casts_shadow: bool) -> World {
    scene_in(casts_shadow, xgc_world::WorldCell::ZERO)
}

fn scene_in(casts_shadow: bool, home: xgc_world::WorldCell) -> World {
    let mut world = World::new_in_cell(home);
    world.set_environment(SceneEnvironment {
        lights: vec![SceneLight {
            name: "Sun".to_string(),
            kind: LightKind::Directional,
            // 斜着打：影子落在投射体旁边（正下方会被投射体自己挡住，看不到）。
            direction: [0.6, -1.0, 0.0],
            position: [0.0; 3],
            color: [1.0; 3],
            intensity: 3.0,
            range: 10.0,
            casts_shadow,
            shadow_resolution: 0,
        }],
        ambient: [0.0; 3],
    });
    // 地面：薄板，顶面在 y = 0。
    world.spawn((
        GlobalTransform {
            position: [0.0, -0.1, 0.0],
            scale: [20.0, 0.2, 20.0],
            ..GlobalTransform::default()
        },
        MeshRenderer {
            model: "builtin://cube".to_string(),
        },
        Material::default(),
    ));
    // 投射体：悬在地面上方。
    world.spawn((
        GlobalTransform {
            position: [0.0, 2.0, 0.0],
            scale: [1.5, 1.5, 1.5],
            ..GlobalTransform::default()
        },
        MeshRenderer {
            model: "builtin://cube".to_string(),
        },
        Material::default(),
    ));
    // 俯视相机：绕着 +X 转 -90°，forward 变成 (0,-1,0)。
    world.spawn((
        GlobalTransform {
            position: [0.0, 6.0, 0.0],
            rotation: [
                -std::f32::consts::FRAC_1_SQRT_2,
                0.0,
                0.0,
                std::f32::consts::FRAC_1_SQRT_2,
            ],
            ..GlobalTransform::default()
        },
        xgc_world::Camera::default(),
    ));
    world
}

fn render(world: &World) -> (Vec<u8>, RenderStats) {
    let context = GpuContext::headless().expect("需要 GPU 适配器");
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "shadow",
            "rgba8unorm",
            128,
            72,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut renderer = Renderer::new(MeshCache::new("."));
    let stats = renderer.render(&context, texture, world).unwrap();
    let pixels = context.read_texture_rgba8(texture, 128, 72).unwrap();
    (pixels, stats)
}

#[test]
fn moving_origin_preserves_temporal_shadow_history() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "origin",
            "rgba8unorm",
            256,
            144,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    for home in [
        xgc_world::WorldCell::ZERO,
        xgc_world::WorldCell { x: 781, z: -782 },
    ] {
        check_history(&gpu, texture, home);
    }
}

fn check_history(gpu: &GpuContext, texture: &wgpu::Texture, home: xgc_world::WorldCell) {
    let mut worlds = [scene_in(true, home), scene_in(true, home)];
    let mut views = [0, 1].map(|_| {
        let mut renderer = Renderer::new(MeshCache::new("."));
        renderer.set_taa(xgc_render::TaaSettings {
            enabled: true,
            ..Default::default()
        });
        renderer
    });
    let mut frames = Vec::new();
    let mut previous: Option<[Vec<u8>; 2]> = None;
    let mut worst = 0.0_f64;
    let mut worst_motion = 0.0_f64;
    let mut worst_peak = 0;
    for i in 0..32 {
        let x = (i as f32 - 15.5) / 64.;
        let z = (15.5 - i as f32) / 128.;
        let mut pair = [Vec::new(), Vec::new()];
        for (k, world) in worlds.iter_mut().enumerate() {
            let cell = if k == 1 {
                xgc_world::WorldCell {
                    x: home.x - i32::from(x < 0.),
                    z: home.z - i32::from(z < 0.),
                }
            } else {
                home
            };
            world.rebase_coordinates(cell);
            let cam = world
                .entity_keys()
                .find(|&(_, key)| world.has::<xgc_world::Camera>(key))
                .unwrap()
                .1;
            let offset = home.relative_to(cell);
            world.get_mut::<GlobalTransform>(cam).unwrap().position =
                [x + offset[0] as f32, 6., z + offset[2] as f32];
            let stats = views[k].render(gpu, texture, world).unwrap();
            assert_eq!(stats.directional_shadow_passes, 4);
            assert_eq!(stats.directional_shadow_draw_calls, 4);
            assert!(!views[k].taa_reprojection_is_reset());
            pair[k] = gpu.read_texture_rgba8(texture, 256, 144).unwrap();
        }
        assert!(pair[0].chunks_exact(4).any(|pixel| pixel != &pair[0][..4]));
        let mut total = 0u64;
        let mut motion = 0u64;
        let mut peak = 0i32;
        for (j, (&a, &b)) in pair[0].iter().zip(&pair[1]).enumerate() {
            if j % 4 == 3 {
                continue;
            }
            let delta = i32::from(a) - i32::from(b);
            total += u64::from(delta.unsigned_abs());
            peak = peak.max(delta.abs());
            if let Some(last) = &previous {
                let before = i32::from(last[0][j]) - i32::from(last[1][j]);
                motion += u64::from((delta - before).unsigned_abs());
            }
        }
        let channels = (256 * 144 * 3) as f64;
        worst = worst.max(total as f64 / channels);
        worst_motion = worst_motion.max(motion as f64 / channels);
        worst_peak = worst_peak.max(peak);
        // 直读当前场景线性颜色，不取 TAA 混合后的历史。将显著偏差定位到像素及其邻域。
        if let Some(dir) = std::env::var_os("XGC_ORIGIN_PROBE") {
            let dir = std::path::Path::new(&dir);
            for (k, pixels) in pair.iter().enumerate() {
                let path = dir.join(format!("{}-{}-{i}-{k}", home.x, home.z));
                std::fs::write(path.with_extension("rgba"), pixels).unwrap();
                std::fs::write(
                    path.with_extension("hdr"),
                    views[k].read_scene_hdr(gpu).unwrap(),
                )
                .unwrap();
            }
        }
        frames.push(
            serde_json::json!({"frame":i,"total":total,"motion":motion,"peak":peak,
            "hashes":pair.each_ref().map(|pixels|xgc_asset::content_digest(pixels))}),
        );
        previous = Some(pair);
    }
    println!(
        "ORIGIN {}",
        serde_json::json!({"home":home,"frames":frames,"adapter":gpu.adapter_info().name,"backend":format!("{:?}",gpu.adapter_info().backend),"spatial":worst,"motion":worst_motion})
    );
    assert!(
        worst < 0.05 && worst_motion < 0.05 && worst_peak <= 16,
        "空间 {worst} 运动 {worst_motion} 通道峰值 {worst_peak}"
    );
}

#[test]
fn caster_darkens_receiver_only_when_shadows_enabled() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    if GpuContext::headless().is_err() {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    }
    let (shadowed, on) = render(&scene(true));
    let (unshadowed, off) = render(&scene(false));
    assert_eq!(shadowed.len(), unshadowed.len());
    assert_eq!(on.directional_shadow_passes, 4);
    assert_eq!(
        on.directional_shadow_draw_calls,
        on.directional_shadow_passes
    );
    assert_eq!(off.directional_shadow_passes, 0);
    assert_eq!(off.directional_shadow_draw_calls, 0);

    let mut darkened = 0usize;
    let mut brightened = 0usize;
    for (on, off) in shadowed.chunks_exact(4).zip(unshadowed.chunks_exact(4)) {
        let delta = i32::from(on[0]) - i32::from(off[0]);
        if delta < -8 {
            darkened += 1;
        } else if delta > 8 {
            brightened += 1;
        }
    }
    let pixels = shadowed.len() / 4;
    assert!(
        darkened > pixels / 200,
        "阴影必须真的落在画面上：只有 {darkened}/{pixels} 个像素变暗"
    );
    assert!(
        darkened < pixels / 2,
        "阴影不应盖住半张图（{darkened}/{pixels}），怀疑拟合或偏置写错"
    );
    assert_eq!(
        brightened, 0,
        "阴影只能让像素变暗，出现 {brightened} 个变亮"
    );
}

#[test]
fn shadow_instance_growth_within_power_of_two_capacity_does_not_overrun() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "shadow-growth",
            "rgba8unorm",
            128,
            72,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut renderer = Renderer::new(MeshCache::new("."));
    let mut world = scene(true);
    let spawn_cube = |world: &mut World, x: f32, z: f32| {
        world.spawn((
            GlobalTransform {
                position: [x, 0.5, z],
                scale: [0.3, 0.3, 0.3],
                ..GlobalTransform::default()
            },
            MeshRenderer {
                model: "builtin://cube".to_string(),
            },
            Material::default(),
        ));
    };
    // 复刻 LanternHarbor 切关：12 个投射体 768 B -> 13 个 832 B，均在 1024 B 内。
    // 两帧必须复用同一渲染器，才能触发历史上错误的阴影缓冲容量判据。
    for i in 0..10 {
        spawn_cube(
            &mut world,
            -1.5 + (i % 5) as f32 * 0.75,
            1.0 + (i / 5) as f32 * 0.5,
        );
    }
    let first = renderer.render(&context, texture, &world).unwrap();
    assert_eq!(first.draws, 12);
    assert_eq!(first.directional_shadow_passes, 4);
    let before = context.read_texture_rgba8(texture, 128, 72).unwrap();

    spawn_cube(&mut world, -2.0, 0.0);
    let second = renderer.render(&context, texture, &world).unwrap();
    assert_eq!(second.draws, 13);
    assert_eq!(second.directional_shadow_passes, 4);
    assert_eq!(
        second.directional_shadow_draw_calls,
        first.directional_shadow_draw_calls
    );
    let after = context.read_texture_rgba8(texture, 128, 72).unwrap();
    assert_ne!(before, after, "新增投射体必须实际进入画面");
}
