use super::instance_buffer_capacity;
use crate::{scratch, textured_glb, GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{GlobalTransform, MeshRenderer, Transform, World};

fn target(gpu: &GpuContext) -> wgpu::Texture {
    gpu.create_resource(&ResourceDesc::texture2d(
        "instanced-variants",
        "rgba8unorm-srgb",
        64,
        64,
        vec![ResourceUsage::ColorAttachment],
    ))
    .unwrap()
    .into_texture()
    .unwrap()
}

// 只在测试线程记录真实创建次数，避免不同设备的并发用例相互污染。
thread_local! {
    pub(super) static CREATED: std::cell::Cell<[u32; 2]> = const { std::cell::Cell::new([0; 2]) };
}

#[test]
fn instanced_variants_follow_draws_and_reuse_the_same_layout() {
    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let texture = target(&gpu);
    let model = |name: &str| {
        (
            GlobalTransform::default(),
            MeshRenderer { model: name.into() },
        )
    };
    // 立方体带顶点法线，三角形走屏幕导数。两种首次出现顺序都要测。
    for (first, second, expected) in [
        ("builtin://cube", "builtin://triangle", [0, 1]),
        ("builtin://triangle", "builtin://cube", [1, 0]),
    ] {
        let mut renderer = Renderer::new(MeshCache::new("."));
        renderer.set_sample_count(1);
        let mut world = World::new();
        world.spawn(model(first));
        CREATED.set([0, 0]);
        for _ in 0..2 {
            assert_eq!(
                renderer.render(&gpu, &texture, &world).unwrap().draw_calls,
                1
            );
            assert_eq!(CREATED.get(), expected, "仅绘制 {first}");
        }
        world.spawn(model(second));
        for _ in 0..2 {
            assert_eq!(
                renderer.render(&gpu, &texture, &world).unwrap().draw_calls,
                2
            );
            assert_eq!(CREATED.get(), [1, 1], "混合帧各编译一次");
        }
    }
}

#[test]
fn instance_buffer_capacity_covers_power_of_two_growth() {
    // 13→16 实例（1248→1536 B）必须落在同一个 2048 B 槽位缓冲里；缓冲按容量分配，
    // 容量按同一函数记账，复用判据才与实际写入范围一致。
    assert_eq!(instance_buffer_capacity(0), 96);
    assert_eq!(instance_buffer_capacity(1), 96);
    assert_eq!(instance_buffer_capacity(96), 128);
    assert_eq!(instance_buffer_capacity(97), 128);
    assert_eq!(instance_buffer_capacity(1248), 2048);
    assert_eq!(instance_buffer_capacity(1536), 2048);
    assert_eq!(instance_buffer_capacity(2048), 2048);
    assert_eq!(instance_buffer_capacity(2049), 4096);
    for need in [96, 1248, 1536, 1920, 2048, 2049, 3072, 4800] {
        assert!(instance_buffer_capacity(need) >= need);
    }
}

// 静态大批次的第一条可见管线须与抽取并行。只在调用线程计数，
// 再补一个异类网格检验确实沿用同一个缓存而没有重复编译。
#[test]
fn static_first_view_compiles_visible_variant_off_the_render_thread() {
    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let texture = target(&gpu);
    for (first, second, expected) in [
        ("builtin://cube", "builtin://triangle", [1, 0]),
        ("builtin://triangle", "builtin://cube", [0, 1]),
    ] {
        let mut renderer = Renderer::new(MeshCache::new("."));
        renderer.set_sample_count(1);
        let mut world = World::new();
        for _ in 0..crate::visibility::MIN_INSTANCES {
            world.spawn((
                GlobalTransform::default(),
                MeshRenderer {
                    model: first.into(),
                },
            ));
        }
        // 抽取失败不能提前发布半套首帧资源。修正同一世界后仍应走完整的首次编译。
        let bad = world.spawn((
            GlobalTransform::default(),
            MeshRenderer {
                model: "../outside.glb".into(),
            },
        ));
        assert!(matches!(
            renderer.render(&gpu, &texture, &world),
            Err(crate::GpuError::Mesh(_))
        ));
        assert_eq!(renderer.gpu_mesh_count(), 0);
        assert!(world.despawn(bad));
        CREATED.set([0, 0]);
        for _ in 0..2 {
            let stats = renderer.render(&gpu, &texture, &world).unwrap();
            assert_eq!(stats.draw_calls, 1);
            assert_eq!(stats.culled_instances, 0);
            assert_eq!(CREATED.get(), [0, 0], "{first} 在绘制线程同步编译");
        }
        world.spawn((
            GlobalTransform::default(),
            MeshRenderer {
                model: second.into(),
            },
        ));
        assert_eq!(
            renderer.render(&gpu, &texture, &world).unwrap().draw_calls,
            2
        );
        assert_eq!(CREATED.get(), expected);
    }
}

// 如果整个批次在相机外，首帧不能占用法线变体。把一个实例移回视口后，
// 应由同一渲染器首次按需创建，连续绘制不再编译。
#[test]
fn invisible_first_batch_waits_for_a_real_draw() {
    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let texture = target(&gpu);
    let mut renderer = Renderer::new(MeshCache::new("."));
    let mut world = World::new();
    let outside = || {
        (
            GlobalTransform::from_local(&Transform {
                position: [20.0, 0.0, 0.0],
                ..Default::default()
            }),
            MeshRenderer {
                model: "builtin://cube".into(),
            },
        )
    };
    let key = world.spawn(outside());
    for _ in 1..crate::visibility::MIN_INSTANCES {
        world.spawn(outside());
    }
    CREATED.set([0, 0]);
    let stats = renderer.render(&gpu, &texture, &world).unwrap();
    assert_eq!(stats.culled_instances, crate::visibility::MIN_INSTANCES);
    assert_eq!(stats.draw_calls, 0);
    assert_eq!(CREATED.get(), [0, 0]);
    assert!(renderer.end_visibility_capture().is_none());
    // 不动相机再次绘制，验证命中缓存仍取到和实例索引一致的整组判定。
    renderer.begin_visibility_capture();
    assert_eq!(renderer.render(&gpu, &texture, &world).unwrap(), stats);
    let captured = renderer.end_visibility_capture().unwrap();
    assert!(captured.game.is_none());
    let sample = captured.scene.unwrap();
    assert_eq!(sample.culled, stats.culled_instances);
    assert_eq!(sample.instances.len(), stats.draws);
    assert!(sample
        .instances
        .iter()
        .all(|i| i.culled && i.group.is_some()));
    assert_eq!(
        sample
            .instances
            .iter()
            .map(|i| i.shadow_culled)
            .sum::<usize>(),
        stats.culled_shadow_instances
    );
    *world.get_mut::<GlobalTransform>(key).unwrap() = GlobalTransform::default();
    for _ in 0..2 {
        renderer.begin_visibility_capture();
        let next = renderer.render(&gpu, &texture, &world).unwrap();
        assert_eq!(next.draw_calls, 1);
        let sample = renderer.end_visibility_capture().unwrap().scene.unwrap();
        let moved = sample
            .instances
            .iter()
            .find(|i| Some(i.entity) == world.entity(key))
            .unwrap();
        assert!(!moved.culled);
        assert_eq!(moved.position, [0.; 3]);
        assert_eq!(
            sample.instances.iter().filter(|i| i.culled).count(),
            next.culled_instances
        );
        assert_eq!(
            sample
                .instances
                .iter()
                .map(|i| i.shadow_culled)
                .sum::<usize>(),
            next.culled_shadow_instances
        );
        assert_eq!(CREATED.get(), [0, 1]);
    }
}

// 首个分区在预取半径内、绘制距离外。等真实 GLB 到达再移近，避免把 IO 竞态
// 当成编译回归。首次绘制不能在主线程编译，没用到的另一种变体仍须按需创建。
#[test]
fn streamed_lod_prepares_only_its_first_variant_off_the_render_thread() {
    use std::time::{Duration, Instant};
    use xgc_world::{Camera, LodGroup, LodLevel};

    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let root = scratch::Scratch::new();
    textured_glb::write_models(&root.0, 1, 32);
    assert!(textured_glb::verify_models(&root.0, 1, 32) > 0);
    let texture = target(&gpu);
    let mut world = World::new();
    world.set_environment(xgc_world::SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    world.spawn((GlobalTransform::default(), Camera::default()));
    let key = world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, -12.0],
            ..Default::default()
        },
        LodGroup {
            levels: vec![LodLevel {
                model: textured_glb::model(0),
                max_distance: 6.0,
            }],
        },
    ));
    let mut renderer = Renderer::for_game(MeshCache::new(&root.0), &world, Default::default());
    renderer.set_sample_count(1);
    CREATED.set([0, 0]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while renderer.gpu_mesh_count() == 0 {
        assert_eq!(
            renderer
                .render_game(&gpu, &texture, &world, &Default::default())
                .unwrap()
                .draw_calls,
            0
        );
        assert!(Instant::now() < deadline, "未收到首个分区");
    }
    world.get_mut::<GlobalTransform>(key).unwrap().position[2] = -4.0;
    for _ in 0..2 {
        assert_eq!(
            renderer
                .render_game(&gpu, &texture, &world, &Default::default())
                .unwrap()
                .draw_calls,
            1
        );
        assert_eq!(CREATED.get(), [0, 0], "首区在绘制线程编译");
    }
    world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://triangle".into(),
        },
    ));
    assert_eq!(
        renderer
            .render_game(&gpu, &texture, &world, &Default::default())
            .unwrap()
            .draw_calls,
        2
    );
    assert_eq!(CREATED.get(), [1, 0]);
}

#[test]
fn streamed_lod_shadow_fit_does_not_import_distant_zones() {
    use xgc_world::{Camera, LodGroup, LodLevel};

    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let root = scratch::Scratch::new();
    textured_glb::write_models(&root.0, 8, 256);
    let texture = target(&gpu);
    let mut world = World::new();
    world.spawn((GlobalTransform::default(), Camera::default()));
    // 保留真正的阴影投射体，防止只跳过没有几何的空帧就通过。
    world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, -4.0],
            ..Default::default()
        },
        MeshRenderer {
            model: "builtin://cube".into(),
        },
    ));
    for zone in 0..8 {
        world.spawn((
            GlobalTransform {
                position: [128.0 + zone as f32, 0.0, -4.0],
                ..Default::default()
            },
            LodGroup {
                levels: vec![LodLevel {
                    model: textured_glb::model(zone),
                    max_distance: 6.0,
                }],
            },
        ));
    }
    let mut renderer = Renderer::for_game(MeshCache::new(&root.0), &world, Default::default());
    let stats = renderer
        .render_game(&gpu, &texture, &world, &Default::default())
        .unwrap();
    assert_eq!(stats.draws, 1);
    assert_eq!(stats.directional_shadow_passes, 4);
    assert!(renderer.meshes().contains("builtin://cube"));
    assert_eq!(
        renderer.meshes().len(),
        1,
        "首帧驻留 {} 字节",
        renderer.meshes().bytes()
    );
}

#[test]
fn streamed_lod_rechecks_the_target_after_background_compilation() {
    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let textures = super::TextureBinding::new(&gpu);
    let format = wgpu::TextureFormat::Rgba16Float;
    let mut cache = super::InstanceCache::default();
    cache.prepare(&gpu, format, &textures, 1, true);
    assert!(!cache.is_empty());
    // 模拟交接之前切换 MSAA。旧变体不能用于 4× 附件，下一次访问应复用重建的管线。
    CREATED.set([0, 0]);
    for _ in 0..2 {
        let pipeline = cache.get(&gpu, format, &textures, 4);
        assert_eq!(pipeline.programs.sample_count, 4);
        pipeline.programs.for_mesh(gpu.device(), true);
        assert_eq!(CREATED.get(), [0, 1]);
    }
}
