//! 同一深度的窄色条以整数像素往返平移，比较运动补偿后的历史与静止对照。
use xgc_render::{
    orthographic_rh, GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage, SceneView,
    TaaSettings,
};
use xgc_world::{GlobalTransform, Material, MeshRenderer, SceneEnvironment, World};

#[test]
fn moving_coplanar_materials_follow_their_entities() {
    let capture = std::env::var_os("XGC_RIGID_MOTION").map(std::path::PathBuf::from);
    let Ok(gpu) = GpuContext::headless() else {
        assert!(capture.is_none(), "采集需要图形设备");
        return;
    };
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "coplanar-motion",
            "rgba8unorm",
            128,
            128,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let target = target.as_texture().unwrap();
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        ambient: [1.; 3],
        lights: vec![],
    });
    let mut bars = Vec::new();
    for i in 0..16 {
        let x = (i as f32 - 7.5) * 4.0 + 0.25;
        for y in [26., -26.] {
            let id = world.spawn((
                GlobalTransform {
                    // 正交尺寸不变，远离眼点以消除两排之间的菲涅尔亮度差。
                    position: [x, y, -1024.],
                    scale: [4., 36., 1.],
                    ..GlobalTransform::default()
                },
                MeshRenderer {
                    model: "builtin://quad".into(),
                },
                Material {
                    base_color: if i % 2 == 0 {
                        [0.95, 0.05, 0.02, 1.]
                    } else {
                        [0.02, 0.05, 0.95, 1.]
                    },
                    ..Material::default()
                },
            ));
            if y > 0. {
                bars.push((id, x));
            }
        }
    }
    let mut views = [0., TaaSettings::default().history_weight].map(|history_weight| {
        let mut view = Renderer::new(MeshCache::new("."));
        view.set_sample_count(1);
        view.set_taa(TaaSettings {
            enabled: true,
            history_weight,
        });
        view
    });
    if let Some(dir) = &capture {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("device.txt"), format!("{:?}", gpu.adapter_info())).unwrap();
    }
    let projection = orthographic_rh(-64., 64., -64., 64., 1., 2048.);
    // 参考图使用同一机位、实际材质和显示转换。关闭抖动，每轴采八个子像素。
    let mut reference = capture.as_ref().map(|dir| {
        let mut renderer = Renderer::new(MeshCache::new("."));
        renderer.set_sample_count(1);
        let large = gpu
            .create_resource(&ResourceDesc::texture2d(
                "coplanar-reference",
                "rgba8unorm",
                1024,
                1024,
                vec![ResourceUsage::ColorAttachment],
            ))
            .unwrap();
        (dir, renderer, large)
    });
    let mut errors = [0_u64; 2];
    let mut accumulated = 0;
    for frame in 0_i32..if capture.is_some() { 96 } else { 24 } {
        let offset = ((frame % 32 - 16).abs() - 8) * 2;
        for &(id, x) in &bars {
            world.get_mut::<GlobalTransform>(id).unwrap().position[0] = x + offset as f32;
        }
        let mut control = Vec::new();
        for (mode, view) in views.iter_mut().enumerate() {
            let scene = SceneView::new(target, (projection, [0.; 3]));
            let stats = view.render_view(&gpu, &world, scene).unwrap();
            assert_eq!(stats.draws, 32);
            let bytes = gpu.read_texture_rgba8(target, 128, 128).unwrap();
            if let Some(dir) = &capture {
                std::fs::write(dir.join(format!("{frame}-{mode}.rgba")), &bytes).unwrap();
            }
            // 两条带距外轮廓至少两像素，仅检验同深度的内部材质边缘。
            let band = |x: i32, y: i32| {
                let mut pixels = Vec::new();
                for row in y..y + 28 {
                    let begin = ((row * 128 + x) * 4) as usize;
                    pixels.extend_from_slice(&bytes[begin..begin + 58 * 4]);
                }
                pixels
            };
            let still = band(35, 76);
            let moving = band(35 + offset, 24);
            assert!(still.iter().step_by(4).max() > still.iter().step_by(4).min());
            errors[mode] += still
                .iter()
                .zip(moving)
                .map(|(&a, b)| u64::from(a.abs_diff(b)))
                .sum::<u64>();
            if mode == 0 {
                control = still;
            } else {
                accumulated += usize::from(control != still);
            }
        }
        if let Some((dir, renderer, large)) = &mut reference {
            let surface = large.as_texture().unwrap();
            let view = SceneView::new(surface, (projection, [0.; 3]));
            assert_eq!(renderer.render_view(&gpu, &world, view).unwrap().draws, 32);
            let data = gpu.read_texture_rgba8(surface, 1024, 1024).unwrap();
            std::fs::write(dir.join(format!("{frame}-reference.rgba")), data).unwrap();
        }
    }
    eprintln!("同深度条带逐通道绝对差 {errors:?}，静止历史混合帧数 {accumulated}");
    assert!(accumulated >= 8);
    assert_eq!(errors, [0, 0]);
}

#[test]
fn motion_requires_matching_history_and_tracks_msaa() {
    let Ok(gpu) = GpuContext::headless() else {
        return;
    };
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "motion-lifetime",
            "rgba8unorm",
            64,
            64,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let projection = orthographic_rh(-2., 2., -2., 2., 0.1, 12.);
    let mut world = World::new();
    let key = world.spawn((
        GlobalTransform {
            position: [0., 0., -3.],
            ..Default::default()
        },
        MeshRenderer {
            model: "builtin://quad".into(),
        },
        Material::default(),
    ));
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer.set_taa(TaaSettings {
        enabled: true,
        ..Default::default()
    });
    let draw = |renderer: &mut Renderer, world: &mut World, dx: f32| {
        if dx != 0. {
            world.get_mut::<GlobalTransform>(key).unwrap().position[0] += dx;
        }
        let scene = SceneView::new(target.as_texture().unwrap(), (projection, [0.; 3]));
        let stats = renderer.render_view(&gpu, world, scene).unwrap();
        assert_eq!(stats.draws, 1);
        stats.passes
    };
    // 换采样档必须同时丢弃历史、深度和运动附件，下一帧才可复用姿态。
    let mut samples = vec![1];
    if gpu.scene_sample_count() > 1 {
        samples.extend([gpu.scene_sample_count(), 1]);
    }
    for count in samples {
        renderer.set_sample_count(count);
        let normal = draw(&mut renderer, &mut world, 0.125);
        assert_eq!(draw(&mut renderer, &mut world, 0.), normal);
        assert_eq!(draw(&mut renderer, &mut world, -0.25), normal + 1);
        assert_eq!(draw(&mut renderer, &mut world, 0.), normal);
        renderer.reset_taa_history();
        assert_eq!(draw(&mut renderer, &mut world, 0.125), normal);
        assert_eq!(draw(&mut renderer, &mut world, 0.125), normal + 1);
        eprintln!("刚体历史与采样切换 {count}×，基础通道 {normal}");
    }
    renderer.set_taa(TaaSettings {
        enabled: true,
        history_weight: 0.,
    });
    let no_history = draw(&mut renderer, &mut world, -0.25);
    assert_eq!(draw(&mut renderer, &mut world, -0.25), no_history);
}

#[test]
fn occluded_motion_does_not_replace_the_front_layer_history() {
    let Ok(gpu) = GpuContext::headless() else {
        return;
    };
    let texture = gpu
        .create_resource(&ResourceDesc::texture2d(
            "motion-occlusion",
            "rgba8unorm",
            64,
            64,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let target = texture.as_texture().unwrap();
    let projection = orthographic_rh(-32., 32., -32., 32., 1., 128.);
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        ambient: [1.; 3],
        lights: vec![],
    });
    // 后层在前层红蓝交界处来回移动。两个视口分别看静止与运动的后层。
    let mut quad = |x, z, size, color| {
        world.spawn((
            GlobalTransform {
                position: [x, 0., z],
                scale: [size, size, 1.],
                ..Default::default()
            },
            MeshRenderer {
                model: "builtin://quad".into(),
            },
            Material {
                base_color: color,
                ..Default::default()
            },
        ))
    };
    quad(-13.75, -32., 28., [1., 0., 0., 1.]);
    quad(14.25, -32., 28., [0., 0., 1., 1.]);
    let hidden = quad(0., -64., 12., [0., 1., 0., 1.]);
    let mut views = [1, 1].map(|samples| {
        let mut view = Renderer::new(MeshCache::new("."));
        view.set_sample_count(samples);
        view.set_taa(TaaSettings {
            enabled: true,
            ..Default::default()
        });
        view
    });
    let mut previous = Vec::new();
    let mut changes = 0;
    for i in 0..16 {
        let mut control = Vec::new();
        let mut passes = 0;
        for (index, view) in views.iter_mut().enumerate() {
            let x = if index == 0 {
                0.
            } else if i % 2 == 0 {
                -3.
            } else {
                3.
            };
            world.get_mut::<GlobalTransform>(hidden).unwrap().position[0] = x;
            let scene = SceneView::new(target, (projection, [0.; 3]));
            let stats = view.render_view(&gpu, &world, scene).unwrap();
            assert_eq!(stats.draws, 3);
            let bytes = gpu.read_texture_rgba8(target, 64, 64).unwrap();
            if index == 0 {
                passes = stats.passes;
                control = bytes;
            } else {
                assert_eq!(stats.passes, passes + usize::from(i != 0));
                assert!(bytes == control, "第 {i} 帧被遮挡的后层污染了前层历史");
            }
        }
        changes += usize::from(i != 0 && control != previous);
        previous = control;
    }
    assert!(changes >= 8, "前层边缘应该随抖动和历史累积发生变化");
}
