use std::hint::black_box;
use std::time::Instant;

use serde_json::json;
use xgc_render::{scene_bounds, Bounds, MeshCache};
use xgc_world::{GlobalTransform, LodGroup, LodLevel, MeshRenderer, World};

use super::{
    assert_world, distribution, sample_count, City, Workload, ALLOCATIONS, ALLOCATION_SAMPLES,
    DEFAULT_SAMPLES, DEFAULT_WARMUP,
};

fn bounds_bits(bounds: Bounds) -> [[u32; 3]; 2] {
    [bounds.min.map(f32::to_bits), bounds.max.map(f32::to_bits)]
}

#[test]
#[ignore = "S1 包围盒 Release 局部计量需要独占 CPU"]
fn scene_bounds_50k() -> Result<(), &'static str> {
    if cfg!(debug_assertions) {
        return Err("S1 局部计量须使用 --release");
    }
    let workload = Workload::from_env();
    assert_eq!(workload.instances, 50_000, "设置 XGC_S1_INSTANCES=50000");
    let warmup = sample_count("XGC_S1_WARMUP", DEFAULT_WARMUP);
    let samples = sample_count("XGC_S1_SAMPLES", DEFAULT_SAMPLES);
    let city = City::write_assets(workload.assets_subdir);
    let world = city.world(&workload);
    assert_world(&world, workload.instances);
    assert_eq!(world.count::<MeshRenderer>(), workload.instances);
    let before = world.state_hash();
    // 旧值是 `e4a5_9548_24e5_0708`：7f311fe 给 `Material` 增加 metallic / roughness
    // 覆盖字段与存在位后，`state_hash` 按组件全部字段名 + 值哈希，因此哈希从
    // e4a5… 变为 7491…；材质最终取值与渲染结果未变（1080p RGBA8 SHA-256 仍为
    // 7cd702ab…），这里只更新场景指纹，不删断言。
    assert_eq!(before, 0x7491_82ba_5e12_d040);

    let mut meshes = MeshCache::new(&city.root);
    let mut measure_bounds = || black_box(scene_bounds(black_box(&world), &mut meshes));
    // 第一次也算预热。用生产调用填充 MeshCache，之后始终复用同一份缓存。
    let expected = bounds_bits(measure_bounds().unwrap().expect("S1 需要实际几何包围盒"));
    let check = |bounds: Bounds| assert_eq!(bounds_bits(bounds), expected);
    for _ in 1..warmup {
        check(measure_bounds().unwrap().unwrap());
    }

    // 只盯整个 scene_bounds 调用，包含内部 Vec 的构造和析构。
    let mut times = Vec::with_capacity(samples);
    for _ in 0..samples {
        let start = Instant::now();
        let result = measure_bounds();
        let elapsed = start.elapsed();
        times.push(elapsed);
        check(result.unwrap().unwrap());
    }

    let mut allocations = Vec::with_capacity(ALLOCATION_SAMPLES);
    for _ in 0..ALLOCATION_SAMPLES {
        ALLOCATIONS.set(Some((0, 0)));
        let result = measure_bounds();
        let (calls, bytes) = ALLOCATIONS.take().unwrap();
        check(result.unwrap().unwrap());
        allocations.push(json!({ "calls": calls, "bytes": bytes }));
    }

    assert_eq!(meshes.len(), 1);
    assert_eq!(world.state_hash(), before);
    let result = json!({
        "instances": workload.instances,
        "warmup": warmup, "samples": samples,
        "world_state_hash": format!("{before:016x}"),
        "bounds_f32_bits": expected,
        "cpu_scene_bounds_ms": distribution(&times),
        "test_thread_allocation_samples": allocations,
    });
    println!("S1_BOUNDS_RESULT {result}");
    Ok(())
}

#[test]
fn scene_bounds_skips_missing_and_loads_in_persistent_id_order() {
    let root = std::env::temp_dir().join(format!("xgc-s1-bounds-missing-{}", std::process::id()));
    let mut meshes = MeshCache::new(root);
    let mut world = World::new();
    for model in ["", "missing.glb", "builtin://no-such-mesh"] {
        world.spawn((
            GlobalTransform::default(),
            MeshRenderer {
                model: model.into(),
            },
        ));
    }
    world.spawn((MeshRenderer {
        model: "../missing-transform.glb".into(),
    },));
    assert!(scene_bounds(&world, &mut meshes).unwrap().is_none());

    let first = "../first-invalid.glb";
    let second = "guid://second-invalid";
    let first_error = meshes.get(first).unwrap_err().to_string();
    let second_error = meshes.get(second).unwrap_err().to_string();
    assert_ne!(first_error, second_error);
    // 按主 LOD 选到的较早坏引用先于 MeshRenderer 中较晚的立方体和坏引用加载。
    world.spawn((
        GlobalTransform::default(),
        LodGroup {
            levels: vec![
                LodLevel::default(),
                LodLevel {
                    model: first.into(),
                    max_distance: 1.0,
                },
                LodLevel {
                    model: "builtin://cube".into(),
                    max_distance: -1.0,
                },
            ],
        },
    ));
    for model in ["builtin://cube", second] {
        world.spawn((
            GlobalTransform::default(),
            MeshRenderer {
                model: model.into(),
            },
        ));
    }
    let error = scene_bounds(&world, &mut meshes).unwrap_err();
    assert_eq!(error.to_string(), first_error);
    assert!(meshes.is_empty(), "较晚的立方体不应先填入缓存");
}
