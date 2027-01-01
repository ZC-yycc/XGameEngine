//! CPU 抽取正确仍可能复用到上一帧的实例缓冲。与同机冷建的完整画面逐字节核对。

use xgc_render::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{Camera, GlobalTransform, Material, MeshRenderer, Transform, World};

#[test]
fn static_instance_buffers_follow_the_draw_list() {
    let context = GpuContext::headless().unwrap();
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "static-edits",
            "rgba8unorm-srgb",
            128,
            128,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap()
        .into_texture()
        .unwrap();
    let fixture = |red| {
        let mut world = World::new();
        world.spawn((
            GlobalTransform::from_local(&Transform {
                position: [0.0, 0.0, 4.0],
                ..Transform::default()
            }),
            Camera {
                active: true,
                ..Camera::default()
            },
        ));
        let key = world.spawn((
            GlobalTransform::from_local(&Transform::default()),
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            Material {
                base_color: [red, 0.5, 0.5, 1.0],
                ..Material::default()
            },
        ));
        (world, key)
    };
    let draw = |renderer: &mut Renderer, world: &World, selected| {
        let stats = renderer
            .render_selected(&context, &target, world, selected)
            .unwrap();
        assert_eq!(stats.draw_calls, 1);
        context.read_texture_rgba8(&target, 128, 128).unwrap()
    };
    let renderer = || Renderer::new(MeshCache::new("."));
    let mut live = renderer();
    let (mut world, key) = fixture(0.25);
    let before = draw(&mut live, &world, None);
    world.get_mut::<Material>(key).unwrap().base_color[0] = 0.9;
    let changed = draw(&mut live, &world, None);
    assert!(before != changed, "材质更新没有上传实例缓冲");
    assert!(changed == draw(&mut renderer(), &world, None));
    *world.get_mut::<GlobalTransform>(key).unwrap() = GlobalTransform::from_local(&Transform {
        position: [0.75, 0.0, 0.0],
        ..Transform::default()
    });
    let moved = draw(&mut live, &world, None);
    assert!(changed != moved && moved == draw(&mut renderer(), &world, None));
    assert!(moved != draw(&mut live, &world, world.entity(key)));
    assert!(moved == draw(&mut live, &world, None));
    let (other, _) = fixture(0.25);
    assert!(before == draw(&mut live, &other, None));
}

#[test]
fn mixed_models_reuse_uploads_and_follow_camera_sun_and_edits() {
    let gpu = GpuContext::headless().unwrap();
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "mixed-frame",
            "rgba8unorm-srgb",
            160,
            120,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap()
        .into_texture()
        .unwrap();
    let mut world = World::new();
    let mut env = xgc_world::SceneEnvironment::default();
    env.lights[0].casts_shadow = true;
    env.lights[0].direction = [0.3, -0.7, -0.4];
    env.lights[0].shadow_resolution = 512;
    world.set_environment(env.clone());
    let pose = |position| {
        GlobalTransform::from_local(&Transform {
            position,
            ..Default::default()
        })
    };
    let eye = world.spawn((
        Transform {
            position: [0., 0., 4.],
            ..Default::default()
        },
        pose([0., 0., 4.]),
        Camera {
            active: true,
            far: 20.,
            ..Camera::default()
        },
    ));
    let mut keys = Vec::new();
    for (x, model) in [(-1.2, "cube"), (0., "sphere"), (1.2, "cube")] {
        keys.push(world.spawn((
            Transform {
                position: [x, 0., 0.],
                ..Default::default()
            },
            pose([x, 0., 0.]),
            MeshRenderer {
                model: format!("builtin://{model}"),
            },
            Material::default(),
        )));
    }
    let renderer = || {
        let mut r = Renderer::new(MeshCache::new("."));
        r.set_sample_count(1);
        r.set_sky(xgc_render::SkySettings {
            enabled: true,
            ..Default::default()
        });
        r
    };
    let draw = |r: &mut Renderer, w: &World, reuse| {
        let stats = r.render(&gpu, &target, w).unwrap();
        assert_eq!(
            (stats.draw_calls, stats.directional_shadow_draw_calls),
            (2, 8)
        );
        assert_eq!(r.last_instance_upload_bytes() == 0, reuse);
        let (_, main, shadow, bytes) = r.last_batch_rebuilds();
        let work = if reuse { (0, 0, 0) } else { (2, 2, 192) };
        assert_eq!((main, shadow, bytes), work);
        gpu.read_texture_rgba8(&target, 160, 120).unwrap()
    };
    let mut live = renderer();
    let mut previous = draw(&mut live, &world, false);
    assert_eq!(live.last_batch_rebuilds().0, 3);
    // 诊断必须保留正常游戏的颜色，命中静态缓存时也能取回同一组投射体。
    {
        let mut probe = renderer();
        assert!(probe.read_scene_hdr(&gpu).is_err());
        let text = xgc_asset::localization::GameText::default();
        let take = |r: &mut Renderer, w: &World| r.probe_rigid_game(&gpu, &target, w, &text);
        let (_, first) = take(&mut probe, &world).unwrap();
        assert!(previous == gpu.read_texture_rgba8(&target, 160, 120).unwrap());
        assert_eq!(first.instances.len(), 3 * 96);
        assert_eq!(first.casters.len(), 3 * 64);
        assert_eq!(first.hdr.len(), 160 * 120 * 8);
        assert!(probe.read_scene_hdr(&gpu).unwrap() == first.hdr);
        assert_eq!(first.shadow_size, 512);
        assert_eq!(first.depth.len(), 4 * 512 * 512 * 4);
        assert!(first.depth.chunks_exact(4).any(|d| {
            let z = f32::from_le_bytes(d.try_into().unwrap());
            (0.0..1.0).contains(&z)
        }));
        let (_, second) = take(&mut probe, &world).unwrap();
        assert_eq!(probe.last_instance_upload_bytes(), 0);
        assert!(first.instances == second.instances && first.casters == second.casters);
        assert!(
            first.frame == second.frame && first.depth == second.depth && first.hdr == second.hdr
        );
        let mut without_shadow = env.clone();
        without_shadow.lights[0].casts_shadow = false;
        world.set_environment(without_shadow);
        assert!(take(&mut probe, &world).is_err());
        let unshadowed = probe.read_scene_hdr(&gpu).unwrap();
        assert_eq!(unshadowed.len(), first.hdr.len());
        assert!(unshadowed != first.hdr);
        world.set_environment(env.clone());
        let (_, restored) = take(&mut probe, &world).unwrap();
        assert!(first.frame == restored.frame && first.depth == restored.depth);
        assert!(previous == gpu.read_texture_rgba8(&target, 160, 120).unwrap());
    }
    for step in 0..4 {
        match step {
            0 => {
                world.for_each_mut::<xgc_world::Animator>(|_, _| unreachable!());
                *world.get_mut::<GlobalTransform>(eye).unwrap() = pose([0.35, 0., 4.]);
            }
            1 => {
                env.lights[0].direction = [-0.45, -0.3, -0.6];
                env.lights[0].color = [1., 0.45, 0.1];
                world.set_environment(env.clone());
            }
            2 => world.get_mut::<Material>(keys[1]).unwrap().base_color = [0., 1., 0., 1.],
            _ => *world.get_mut::<GlobalTransform>(keys[1]).unwrap() = pose([0., 0.5, 0.]),
        }
        if step == 3 {
            live.set_rigid_pack_clock(Some(|| [7, 11, 13]));
        }
        live.begin_rigid_pack_markers();
        let actual = draw(&mut live, &world, step < 2);
        live.end_cpu_markers();
        let pack = live.take_rigid_pack_timings();
        if step < 2 {
            assert!(pack.is_none());
        } else {
            let pack = pack.unwrap();
            assert_eq!(pack.previous_bytes, if step == 2 { 0 } else { 3 * 96 });
            assert_eq!(pack.requested_bytes, 3 * 96);
            assert_eq!(pack.tasks.len(), 2);
            if step == 3 {
                assert_eq!(pack.clocks, vec![[[7, 11, 13]; 2]; 2]);
                live.set_rigid_pack_clock(None);
            } else {
                assert!(pack.clocks.is_empty());
            }
        }
        assert_eq!(
            live.last_batch_rebuilds().0,
            if step == 2 { 3 } else { 0 },
            "只有材质修改要求重新提取多模型列表，第 {step} 轮"
        );
        assert!(actual != previous, "第 {step} 次修改未影响画面");
        assert!(
            actual == draw(&mut renderer(), &world, false),
            "第 {step} 次修改与完整重建画面不符"
        );
        previous = actual;
    }
    // 换区当步已绘制新坐标。下一步的根传播若未改值，主通道和四级阴影都应复用。
    world.get_mut::<Transform>(eye).unwrap().position[0] = 0.35;
    world.get_mut::<Transform>(keys[1]).unwrap().position[1] = 0.5;
    world.rebase_coordinates(xgc_world::WorldCell { x: 1, z: 0 });
    let shifted = draw(&mut live, &world, false);
    assert_eq!(live.last_batch_rebuilds().0, 0);
    assert!(world.try_write_root_globals());
    let next = draw(&mut live, &world, true);
    assert!(shifted == next && next == draw(&mut renderer(), &world, false));

    // 即使局部写入后的版本已被绘制观察，只要全局值待更新，也必须刷新缓冲。
    world.get_mut::<Transform>(keys[1]).unwrap().position[1] = -0.5;
    assert!(draw(&mut live, &world, false) == next);
    assert!(world.try_write_root_globals());
    let moved = draw(&mut live, &world, false);
    assert_eq!(live.last_batch_rebuilds().0, 0);
    assert!(next != moved && moved == draw(&mut renderer(), &world, false));

    let tr = world.get_mut::<GlobalTransform>(keys[2]).unwrap();
    tr.rotation = [0., 0.6, 0., 0.8];
    tr.scale = [0.25, 0.5, 2.];
    let rotated = draw(&mut live, &world, false);
    assert_eq!(live.last_batch_rebuilds().0, 0);
    assert!(rotated != moved && rotated == draw(&mut renderer(), &world, false));
    world.get_mut::<MeshRenderer>(keys[2]).unwrap().model = "builtin://sphere".into();
    let changed = draw(&mut live, &world, false);
    assert_eq!(live.last_batch_rebuilds().0, 3);
    assert!(changed != rotated && changed == draw(&mut renderer(), &world, false));

    // 关闭投影期间连续移动，主通道不能看到保留在工作区的旧矩阵。再开投影时全部重写。
    env.lights[0].casts_shadow = false;
    world.set_environment(env.clone());
    let unlit = |r: &mut Renderer, w: &World| {
        let stats = r.render(&gpu, &target, w).unwrap();
        assert_eq!((stats.draw_calls, stats.directional_shadow_passes), (2, 0));
        gpu.read_texture_rgba8(&target, 160, 120).unwrap()
    };
    let mut last = unlit(&mut live, &world);
    for y in [0.4, -0.3] {
        world.get_mut::<GlobalTransform>(keys[1]).unwrap().position[1] = y;
        live.begin_rigid_pack_markers();
        let next = unlit(&mut live, &world);
        live.end_cpu_markers();
        assert!(live.take_rigid_pack_timings().is_none());
        assert!(last != next && next == unlit(&mut renderer(), &world));
        last = next;
    }
    env.lights[0].casts_shadow = true;
    world.set_environment(env);
    live.begin_rigid_pack_markers();
    let restored = live.render(&gpu, &target, &world).unwrap();
    live.end_cpu_markers();
    assert_eq!(restored.directional_shadow_passes, 4);
    assert_eq!(
        live.take_rigid_pack_timings().unwrap().previous_bytes,
        3 * 96
    );
    assert!(
        gpu.read_texture_rgba8(&target, 160, 120).unwrap() == draw(&mut renderer(), &world, false)
    );
}

// 2,047 项走完整投射。增加一份重合球体触发大批次，范围与像素应当不变。
#[test]
#[ignore = "需要设备支持 4096² 四级方向光与单层 64 MiB 存储缓冲"]
fn full_resolution_probe_reads_depth_one_layer_at_a_time() {
    let gpu = GpuContext::headless().unwrap();
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "full-cascade-probe",
            "rgba8unorm-srgb",
            161,
            119,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap()
        .into_texture()
        .unwrap();
    let mut world = World::new();
    let mut env = xgc_world::SceneEnvironment::default();
    env.lights[0].casts_shadow = true;
    env.lights[0].shadow_resolution = 4096;
    env.lights[0].direction = [0.3, -0.7, -0.4];
    world.set_environment(env);
    world.spawn((
        GlobalTransform {
            position: [0., 0., 4.],
            ..Default::default()
        },
        Camera {
            active: true,
            far: 20.,
            ..Default::default()
        },
    ));
    for (x, model) in [(-1.2, "cube"), (0., "sphere"), (1.2, "cube")] {
        world.spawn((
            GlobalTransform {
                position: [x, 0., 0.],
                ..Default::default()
            },
            MeshRenderer {
                model: format!("builtin://{model}"),
            },
            Material::default(),
        ));
    }
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer.set_sample_count(1);
    let (_, frame) = renderer
        .probe_rigid_game(&gpu, &target, &world, &Default::default())
        .unwrap();
    assert_eq!(frame.shadow_size, 4096);
    let layer = 4096 * 4096 * 4;
    assert_eq!(frame.depth.len(), 4 * layer);
    let coverage: Vec<_> = frame
        .depth
        .chunks_exact(layer)
        .map(|bytes| {
            bytes
                .chunks_exact(4)
                .filter(|&d| f32::from_le_bytes(d.try_into().unwrap()) < 1.)
                .count()
        })
        .collect();
    assert!(coverage.iter().any(|&n| n > 0));
    assert!(coverage.windows(2).any(|pair| pair[0] != pair[1]));
    assert_eq!(frame.hdr.len(), 161 * 119 * 8);
    assert_eq!(frame.hdr, renderer.read_scene_hdr(&gpu).unwrap());
}

#[test]
fn empty_cascades_are_cleared_and_repopulated_with_each_view() {
    use xgc_world::{SceneEnvironment, SceneLight, WorldCell};
    let gpu = GpuContext::headless().unwrap();
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "cascade-switch",
            "rgba8unorm-srgb",
            160,
            120,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap()
        .into_texture()
        .unwrap();
    let text = xgc_asset::localization::GameText::default();
    let (gpu, target, text) = (&gpu, &target, &text);
    let fixture = |count: usize| {
        let mut world = World::new();
        let mut env = SceneEnvironment::default();
        env.lights[0] = SceneLight {
            casts_shadow: true,
            shadow_resolution: 512,
            ..SceneLight::directional("sun", [0.38, -0.26, -1.], [1.; 3], 2.)
        };
        world.set_environment(env);
        let eye = world.spawn((
            GlobalTransform {
                position: [0., 0., 108.],
                ..Default::default()
            },
            Camera {
                fov_y_deg: 60.,
                near: 0.25,
                far: 4000.,
                active: true,
            },
        ));
        let mut keys = Vec::new();
        for i in 0..count {
            let index = if i == 2047 { 2045 } else { i };
            let model = if index % 2 == 0 {
                "builtin://cube"
            } else {
                "builtin://sphere"
            };
            keys.push(world.spawn((
                GlobalTransform {
                    position: [(index % 64) as f32 - 31.5, (index / 64) as f32 - 15.5, 0.],
                    ..Default::default()
                },
                MeshRenderer {
                    model: model.into(),
                },
                Material::default(),
            )));
        }
        let rows: std::collections::HashMap<_, _> = keys
            .iter()
            .copied()
            .enumerate()
            .map(|(i, k)| (world.entity(k).unwrap(), i))
            .collect();
        let mut renderer = Renderer::new(MeshCache::new("."));
        renderer.set_sample_count(1);
        renderer.set_shadow_settings(xgc_render::ShadowSettings {
            softness: 0.,
            cascade_blend: 0.1,
        });
        move |step: usize| {
            match step {
                1 => {
                    for (&key, pos) in keys.iter().zip([
                        [0., 0., 103.],
                        [0., 2., 94.],
                        [-2., -3., 78.],
                        [-6., 0., 103.],
                    ]) {
                        world.get_mut::<GlobalTransform>(key).unwrap().position = pos;
                    }
                }
                2 => {
                    // 近处视锥外的投射体也可能落入方向光裁剪体。
                    world.get_mut::<GlobalTransform>(keys[3]).unwrap().position[0] = -14.;
                }
                8 | 10 => {
                    // 两种模型的第二个可见区间移到另一端，保持提交数量，替换实际槽号。
                    let (show, hide) = if step == 8 {
                        (1024, 1920)
                    } else {
                        (1920, 1024)
                    };
                    for j in 0..2 {
                        world
                            .get_mut::<GlobalTransform>(keys[show + j])
                            .unwrap()
                            .position = [1. + j as f32, -1., 103.];
                        world
                            .get_mut::<GlobalTransform>(keys[hide + j])
                            .unwrap()
                            .position[2] = 0.;
                    }
                }
                3 => {
                    for &key in keys[..4].iter().chain(&keys[1920..1922]) {
                        world.get_mut::<GlobalTransform>(key).unwrap().position[2] = 0.;
                    }
                }
                4 => {
                    world.rebase_coordinates(WorldCell { x: 1, z: -1 });
                }
                5 => {
                    world.get_mut::<GlobalTransform>(eye).unwrap().position[2] -= 107.5;
                }
                6 => {
                    world.get_mut::<GlobalTransform>(eye).unwrap().position[2] += 107.5;
                }
                _ => {}
            }
            renderer.begin_visibility_capture();
            let (stats, frame) = renderer
                .probe_rigid_game(gpu, target, &world, text)
                .unwrap();
            let captured = renderer.end_visibility_capture().unwrap().game.unwrap();
            assert_eq!(stats.draws, count);
            assert_eq!(stats.directional_shadow_passes, 4);
            let skipped = stats.culled_shadow_instances;
            assert_eq!(captured.shadow_culled, skipped);
            assert_eq!(
                captured
                    .instances
                    .iter()
                    .map(|t| t.shadow_culled)
                    .sum::<usize>(),
                skipped
            );
            let near = matches!(step, 1 | 2 | 8..=11);
            if count == 2047 || (!near && step != 5) {
                let layers = if count == 2047 { 0 } else { 3 };
                assert_eq!(stats.directional_shadow_draw_calls, (4 - layers) * 2);
                assert!(captured.instances.iter().all(|t| t.shadow_culled == layers));
            } else if near {
                assert_eq!(stats.directional_shadow_draw_calls, 8);
                let submitted = if step >= 8 { 32 } else { 16 };
                assert_eq!(skipped, 3 * (count - submitted));
                for t in &captured.instances {
                    let i = rows[&t.entity];
                    let second = if step >= 10 { 1920 } else { 1024 };
                    let visible = i < 16 || (step >= 8 && (second..second + 16).contains(&i));
                    assert_eq!(t.shadow_culled, if visible { 0 } else { 3 });
                }
            } else {
                // 相机进入物体阵列后，近处物体可进入多个级联，远离视锥的组则四级都不可见。
                // 此时不能再将跨层累计的实例数解释成整层数量。
                assert!(captured.instances.iter().any(|t| t.shadow_culled < 3));
                assert!(captured.instances.iter().any(|t| t.shadow_culled == 4));
                assert!(captured.instances.iter().all(|t| t.shadow_culled <= 4));
            }
            if matches!(step, 5..=7 | 9 | 11) {
                assert_eq!(renderer.last_batch_rebuilds().3, 0);
            }
            (skipped, frame)
        }
    };
    let mut control = fixture(2047);
    let mut grouped = fixture(2048);
    let mut previous = Vec::new();
    for step in [0, 1, 2, 8, 9, 10, 11, 3, 4, 5, 6, 7] {
        let (full, a) = control(step);
        let (skipped, b) = grouped(step);
        assert_eq!(full, 0);
        assert!(
            a.frame == b.frame && a.depth == b.depth && a.hdr == b.hdr,
            "第 {step} 步输出与完整投射不同"
        );
        let clear: Vec<_> = b
            .depth
            .chunks_exact(512 * 512 * 4)
            .map(|layer| layer.chunks_exact(4).all(|v| v == 1f32.to_le_bytes()))
            .collect();
        if matches!(step, 0 | 3 | 4 | 6 | 7) {
            assert_eq!(clear, [true, true, true, false]);
            assert_eq!(skipped, 3 * 2048);
        } else if matches!(step, 1 | 2 | 8..=11) {
            assert_eq!(clear, [false; 4]);
            if matches!(step, 2 | 8 | 10) {
                assert!(previous != b.depth);
            }
        } else {
            assert_eq!(step, 5);
            assert!(clear[..3].contains(&false));
            assert!(previous != b.depth);
        }
        previous = b.depth;
    }
}
