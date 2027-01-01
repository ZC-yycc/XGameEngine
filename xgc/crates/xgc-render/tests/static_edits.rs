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
        let actual = draw(&mut live, &world, step < 2);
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
}
