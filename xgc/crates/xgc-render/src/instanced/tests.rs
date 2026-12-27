use super::instance_buffer_capacity;

// 只在测试线程记录真实创建次数，避免不同设备的并发用例相互污染。
thread_local! {
    pub(super) static CREATED: std::cell::Cell<[u32; 2]> = const { std::cell::Cell::new([0; 2]) };
}

#[test]
fn instanced_variants_follow_draws_and_reuse_the_same_layout() {
    use crate::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
    use xgc_world::{GlobalTransform, MeshRenderer, World};

    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let texture = gpu
        .create_resource(&ResourceDesc::texture2d(
            "instanced-variants",
            "rgba8unorm-srgb",
            64,
            64,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap()
        .into_texture()
        .unwrap();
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
