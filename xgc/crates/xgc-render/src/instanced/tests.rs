use super::instance_buffer_capacity;
use crate::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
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
    *world.get_mut::<GlobalTransform>(key).unwrap() = GlobalTransform::default();
    for _ in 0..2 {
        assert_eq!(
            renderer.render(&gpu, &texture, &world).unwrap().draw_calls,
            1
        );
        assert_eq!(CREATED.get(), [0, 1]);
    }
}
