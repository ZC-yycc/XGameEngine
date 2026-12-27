//! 从绘制距离外走进一组 LOD 时，先看到最远的有限级，再逐级走近。
//! 不用线程完成的先后顺序证明选择正确，直接检查进入边界之前的驻留表。

use super::*;
use crate::{GpuContext, Renderer, ResourceDesc, ResourceUsage};
use std::path::Path;
use xgc_world::{Camera, LodLevel, SceneEnvironment};

#[path = "../../tests/support/textured_glb.rs"]
mod textured_glb;
use textured_glb::{model, verify_models, write_models};

fn level(name: &str, max_distance: f32) -> LodLevel {
    LodLevel {
        model: name.into(),
        max_distance,
    }
}

fn candidate(world: &World, z: f32, bias: f32, cache: &MeshCache) -> Option<String> {
    nearest_unloaded_model(
        world,
        [0.0, 0.0, z],
        bias,
        PREFETCH_RADIUS,
        cache,
        &ModelPrefetch::new(),
    )
}

#[test]
fn cpu_first_crossed_limit_even_when_levels_are_unsorted() {
    let mut world = World::new();
    let key = world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "unused".into(),
        },
        LodGroup {
            levels: vec![
                level("near", 5.0),
                level("far", 12.0),
                level("", 80.0),
                level("tie", 12.0),
                level("middle", 8.0),
            ],
        },
    ));
    let cache = MeshCache::new(".");
    assert_eq!(world.primary_model(key), Some("near"));
    assert_eq!(world.model_at_distance(key, || 25.0, 2.0), None);
    assert_eq!(world.model_at_distance(key, || 24.0, 2.0), Some("far"));
    assert_eq!(candidate(&world, 25.0, 2.0, &cache).as_deref(), Some("far"));
    assert_eq!(
        candidate(&world, 25.0, 0.0, &cache).as_deref(),
        Some("near")
    );
    assert!(candidate(&world, PREFETCH_RADIUS + 1.0, 1.0, &cache).is_none());
    let distances = model_distances(&world, [0.0, 0.0, 25.0], 2.0);
    assert_eq!(distances, HashMap::from([("far".to_owned(), 25.0)]));
}

#[test]
fn cpu_resident_outer_level_should_not_hide_the_next_load() {
    let mut world = World::new();
    world.spawn((
        GlobalTransform::default(),
        LodGroup {
            levels: vec![
                level("near", 5.0),
                level("middle", 8.0),
                level("far", 12.0),
                level("builtin://cube", 0.0),
            ],
        },
    ));
    let mut cache = MeshCache::new(".");
    assert_eq!(candidate(&world, 14.0, 1.0, &cache).as_deref(), Some("far"));
    cache.insert_prefetched("far", Mesh::fullscreen_triangle());
    assert_eq!(
        candidate(&world, 12.0, 1.0, &cache).as_deref(),
        Some("middle")
    );
    assert_eq!(
        model_distances(&world, [0.0, 0.0, 12.0], 1.0),
        HashMap::from([("middle".to_owned(), 12.0), ("far".to_owned(), 12.0)])
    );
    cache.insert_prefetched("middle", Mesh::fullscreen_triangle());
    assert_eq!(candidate(&world, 6.0, 1.0, &cache).as_deref(), Some("near"));
    assert_eq!(
        candidate(&world, 11.0, 0.0, &cache).as_deref(),
        Some("near")
    );
}

#[test]
fn cpu_visible_precedes_next_and_cooldown_expires() {
    let mut world = World::new();
    let key = world.spawn((
        GlobalTransform::default(),
        LodGroup {
            levels: vec![
                level("inner", 5.0),
                level("outer", 10.0),
                level("outer", 0.0),
            ],
        },
    ));
    let cache = MeshCache::new(".");
    let mut prefetch = ModelPrefetch::new();
    let pick = |queue: &ModelPrefetch| {
        nearest_unloaded_model(
            &world,
            [0.0, 0.0, 8.0],
            f32::NAN,
            PREFETCH_RADIUS,
            &cache,
            queue,
        )
    };
    assert_eq!(pick(&prefetch).as_deref(), Some("outer"));
    prefetch.inflight.insert("outer".into());
    assert_eq!(pick(&prefetch).as_deref(), Some("inner"));
    prefetch.failed.insert("inner".into(), Instant::now());
    assert_eq!(pick(&prefetch), None);
    prefetch
        .failed
        .insert("inner".into(), Instant::now() - PREFETCH_FAILURE_COOLDOWN);
    assert!(prefetch.expire_failures());
    assert_eq!(pick(&prefetch).as_deref(), Some("inner"));
    assert_eq!(
        world
            .models_for_approach(key, 15.0, 1.0)
            .collect::<Vec<_>>(),
        ["outer"]
    );
    assert_eq!(
        world.model_at_distance(key, || panic!("禁用 LOD 不需要距离"), -1.0),
        Some("inner")
    );
}

fn traverse(context: &GpuContext, root: &Path, pairs: usize, require_hits: bool) {
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "lod-approach",
            "rgba8unorm",
            128,
            72,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut renderer = Renderer::new(MeshCache::new(root));
    renderer.set_sample_count(1);
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    let camera = world.spawn((GlobalTransform::default(), Camera::default()));
    for i in 0..pairs {
        world.spawn((
            GlobalTransform {
                position: [i as f32 * 256.0, 0.0, 0.0],
                ..Default::default()
            },
            LodGroup {
                levels: vec![level(&model(i * 2), 5.0), level(&model(i * 2 + 1), 12.0)],
            },
        ));
    }

    let started = Instant::now();
    let mut colors = HashSet::new();
    for i in 0..pairs {
        let near = model(i * 2);
        let far = model(i * 2 + 1);
        let mut admissions = [false; 2];
        let mut submit = [0u128; 2];
        let mut pixels = [0u32; 2];
        // 两端都给一次模型预取的机会，不限定必须是哪一级。第二次进入前也等
        // 两级都就绪。所有等候、读回、绘制均计入整段墙钟，另报跨边界提交。
        for (stage, z) in [16.0, 8.0, 4.0].into_iter().enumerate() {
            world.get_mut::<GlobalTransform>(camera).unwrap().position = [i as f32 * 256.0, 0.0, z];
            if stage > 0 {
                admissions[stage - 1] =
                    renderer
                        .meshes()
                        .contains(if stage == 1 { &far } else { &near });
            }
            let begin = Instant::now();
            let mut first = true;
            loop {
                let stats = renderer.render(context, texture, &world).unwrap();
                let elapsed = begin.elapsed();
                assert_eq!(stats.draws, usize::from(stage > 0));
                let rgba = context.read_texture_rgba8(texture, 128, 72).unwrap();
                if first && stage > 0 {
                    submit[stage - 1] = elapsed.as_nanos();
                    let index = 4 * (36 * 128 + 64);
                    let pixel = u32::from_be_bytes(rgba[index..index + 4].try_into().unwrap());
                    assert_ne!(pixel, 0x000000ff);
                    assert!(colors.insert(pixel));
                    pixels[stage - 1] = pixel;
                }
                first = false;
                if stage == 2
                    || (stage == 0
                        && (renderer.meshes().contains(&near) || renderer.meshes().contains(&far)))
                    || (stage == 1
                        && renderer.meshes().contains(&near)
                        && renderer.meshes().contains(&far))
                {
                    break;
                }
                assert!(begin.elapsed() < Duration::from_secs(10), "预取没有完成");
                std::thread::yield_now();
            }
        }
        println!("LOD zone={i} far_ready={} near_ready={} far_ns={} near_ns={} far_rgba={:08x} near_rgba={:08x}",
            admissions[0], admissions[1], submit[0], submit[1], pixels[0], pixels[1]);
        if require_hits {
            assert_eq!(admissions, [true; 2], "远级和近级都应提前就绪");
        }
        assert_eq!(renderer.meshes().len(), (i + 1) * 2);
        assert_eq!(renderer.gpu_mesh_count(), (i + 1) * 2);
    }
    println!(
        "LOD meshes={} colors={} wall_ns={}",
        renderer.meshes().len(),
        colors.len(),
        started.elapsed().as_nanos()
    );
}

#[test]
fn real_lod_entry_already_has_the_visible_mesh() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let dir = std::env::temp_dir().join(format!(
        "xgc-approach-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    write_models(&dir, 4, 32);
    verify_models(&dir, 4, 32);
    traverse(&context, &dir, 2, true);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "独占 GPU，XGC_LOD_ASSETS 指向 24 份 2048² GLB 的独立副本"]
fn measure_entry() {
    if cfg!(debug_assertions) {
        panic!("只接受 Release");
    }
    let root = std::env::var_os("XGC_LOD_ASSETS").unwrap();
    let root = Path::new(&root);
    let bytes = verify_models(root, 24, 2048);
    let context = GpuContext::headless().unwrap();
    let adapter = context.adapter_info();
    assert!(matches!(
        adapter.device_type,
        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
    ));
    println!("LOD bytes={bytes} adapter={adapter:?}");
    traverse(&context, root, 12, false);
}

/// 相机静止时也会有物体靠近，同一实体还能在编辑器中直接换模型。
#[test]
fn stationary_camera_tracks_moving_and_replaced_levels() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let dir = std::env::temp_dir().join(format!(
        "xgc-stationary-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    write_models(&dir, 3, 32);
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "lod-stationary",
            "rgba8unorm",
            128,
            72,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let mut renderer = Renderer::new(MeshCache::new(&dir));
    renderer.set_sample_count(1);
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    world.spawn((GlobalTransform::default(), Camera::default()));
    let key = world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, -110.0],
            ..Default::default()
        },
        LodGroup {
            levels: vec![level(&model(0), 5.0)],
        },
    ));
    let render = |renderer: &mut Renderer, world: &World| {
        renderer
            .render(&context, target.as_texture().unwrap(), world)
            .unwrap()
            .draws
    };
    assert_eq!(render(&mut renderer, &world), 0);
    assert!(!renderer.meshes().contains(&model(0)));
    world.get_mut::<GlobalTransform>(key).unwrap().position[2] = -16.0;
    for i in 0..3 {
        match i {
            1 => {
                world.get_mut::<LodGroup>(key).unwrap().levels =
                    vec![level(&model(2), 5.0), level(&model(1), 10.0)]
            }
            2 => renderer.set_lod_bias(2.0),
            _ => {}
        }
        let start = Instant::now();
        let name = model(i);
        while !renderer.meshes().contains(&name) {
            assert_eq!(render(&mut renderer, &world), usize::from(i == 2));
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "静止相机下没有预取 {name}"
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn first_visible_frame_finishes_after_device_handoff() {
    let dir = std::env::temp_dir().join(format!(
        "xgc-launch-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    write_models(&dir, 1, 32);
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 4.0],
            ..Default::default()
        },
        Camera::default(),
    ));
    world.spawn((
        GlobalTransform::default(),
        LodGroup {
            levels: vec![level(&model(0), 8.0)],
        },
    ));
    let mut renderer = Renderer::for_game(MeshCache::new(&dir), &world, Default::default());
    let Ok(context) = GpuContext::headless() else {
        drop(renderer);
        std::fs::remove_dir_all(dir).unwrap();
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "lod-first-frame",
            "rgba8unorm",
            128,
            72,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    assert_eq!(renderer.render(&context, texture, &world).unwrap().draws, 1);
    assert!(renderer.meshes().contains(&model(0)));
    assert_eq!(renderer.gpu_mesh_count(), 1);
    let rgba = context.read_texture_rgba8(texture, 128, 72).unwrap();
    let center = 4 * (36 * 128 + 64);
    assert_ne!(rgba[center..center + 4], [0, 0, 0, 255]);
    std::fs::remove_dir_all(dir).unwrap();
}
