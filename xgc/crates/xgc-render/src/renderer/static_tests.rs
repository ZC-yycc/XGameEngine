use super::*;
use xgc_world::{GlobalTransform, Material};

fn fixture(red: f32) -> (World, xgc_base::EntityKey) {
    let mut world = World::new();
    let key = world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Material {
            base_color: [red, 0.5, 0.5, 1.0],
            ..Material::default()
        },
    ));
    (world, key)
}

#[test]
fn parallel_extraction_preserves_order_and_observes_cache_and_writes() {
    let (mut world, key) = fixture(0.25);
    // 两种列布局和不足一块的尾部。每个位置不同，错序或漏项都会改变结果。
    for i in 1..10_003 {
        let transform = GlobalTransform {
            position: [i as f32, 1.0, -2.0],
            ..GlobalTransform::default()
        };
        let model = MeshRenderer {
            model: "builtin://cube".into(),
        };
        if i % 2 == 0 {
            world.spawn((transform, model));
        } else {
            world.spawn((transform, model, Material::default()));
        }
    }
    let mut serial = Renderer::new(MeshCache::new("."));
    let mut parallel = Renderer::new(MeshCache::new("."));
    assert_eq!(serial.parallel_threads(), 1);
    parallel.set_parallel_threads(4).unwrap();
    for invalid in [0, 65] {
        assert!(parallel.set_parallel_threads(invalid).is_err());
        assert_eq!(parallel.parallel_threads(), 4);
    }
    for red in [0.25, 0.75] {
        world.get_mut::<Material>(key).unwrap().base_color[0] = red;
        let a = serial.prepared_list(&world, [0.0; 3], None, None).unwrap();
        let b = parallel
            .prepared_list(&world, [0.0; 3], None, None)
            .unwrap();
        assert_eq!(a.len(), 10_003);
        assert!(a == b);
        assert_eq!(serial.last_view_workers(), 0);
        assert!((1..=4).contains(&parallel.last_view_workers()));
        let cached = parallel
            .prepared_list(&world, [1.0; 3], None, None)
            .unwrap();
        assert!(Arc::ptr_eq(&b, &cached));
        assert_eq!(parallel.last_view_workers(), 0);
    }
    parallel.set_parallel_threads(1).unwrap();
    let selection = world.entity(key);
    let a = serial
        .prepared_list(&world, [0.0; 3], selection, None)
        .unwrap();
    let b = parallel
        .prepared_list(&world, [0.0; 3], selection, None)
        .unwrap();
    assert!(a == b);
    assert_eq!(parallel.last_view_workers(), 0);
}

#[test]
fn static_list_survives_camera_motion_but_not_selection() {
    let mut renderer = Renderer::new(MeshCache::new("."));
    let (mut world, key) = fixture(0.2);
    let camera = world.spawn((GlobalTransform::default(), xgc_world::Camera::default()));
    let first = renderer
        .prepared_list(&world, [0.0; 3], None, None)
        .unwrap();
    *world.get_mut::<GlobalTransform>(camera).unwrap() = GlobalTransform::default();
    let moved = renderer
        .prepared_list(&world, [1.0; 3], None, None)
        .unwrap();
    assert!(Arc::ptr_eq(&first, &moved));
    let selected = renderer
        .prepared_list(&world, [1.0; 3], world.entity(key), None)
        .unwrap();
    assert_ne!(moved.items[0].color, selected.items[0].color);
}

#[test]
fn mixed_list_drops_on_secondary_model_edits_and_eviction() {
    let (mut world, _) = fixture(0.25);
    let second = world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://sphere".into(),
        },
        Material::default(),
    ));
    let mut renderer = Renderer::new(MeshCache::new("."));
    let first = renderer.prepared_list(&world, [0.; 3], None, None).unwrap();
    let cached = renderer.prepared_list(&world, [1.; 3], None, None).unwrap();
    assert!(Arc::ptr_eq(&first, &cached));
    world.get_mut::<Material>(second).unwrap().base_color[0] = 0.25;
    let changed = renderer.prepared_list(&world, [1.; 3], None, None).unwrap();
    assert_ne!(first.items[1].color, changed.items[1].color);
    world.get_mut::<GlobalTransform>(second).unwrap().position[0] = 2.;
    let moved = renderer.prepared_list(&world, [1.; 3], None, None).unwrap();
    assert_ne!(changed.items[1].transform, moved.items[1].transform);
    let _ = renderer.meshes.get("builtin://cube").unwrap();
    renderer
        .meshes
        .set_budget_bytes(renderer.meshes.bytes() - 1);
    assert!(renderer.meshes.contains("builtin://cube"));
    assert!(!renderer.meshes.contains("builtin://sphere"));
    renderer.trim_models(&world, [1.; 3]);
    assert!(renderer.static_draw_cache.is_none());
    renderer.meshes.set_budget_bytes(usize::MAX);
    let rebuilt = renderer.prepared_list(&world, [1.; 3], None, None).unwrap();
    assert_eq!(moved.items[1].transform, rebuilt.items[1].transform);
    assert!(renderer.meshes.contains("builtin://sphere"));
}

#[test]
fn static_list_observes_typed_and_bulk_writes() {
    let mut renderer = Renderer::new(MeshCache::new("."));
    let (mut world, key) = fixture(0.25);
    let first = renderer
        .prepared_list(&world, [0.0; 3], None, None)
        .unwrap();
    world.get_mut::<Material>(key).unwrap().base_color[0] = 0.75;
    let changed = renderer
        .prepared_list(&world, [0.0; 3], None, None)
        .unwrap();
    assert_ne!(first.items[0].color, changed.items[0].color);
    world.for_each2_mut::<GlobalTransform, Material>(|_, tr, _| {
        *tr = GlobalTransform::from_local(&xgc_world::Transform {
            position: [1.0; 3],
            ..xgc_world::Transform::default()
        });
    });
    let moved = renderer
        .prepared_list(&world, [0.0; 3], None, None)
        .unwrap();
    assert_ne!(changed.items[0].transform, moved.items[0].transform);
    world.get_mut::<MeshRenderer>(key).unwrap().model.clear();
    assert!(renderer
        .prepared_list(&world, [0.0; 3], None, None)
        .unwrap()
        .is_empty());
}

#[test]
fn static_list_is_local_to_one_world_even_at_equal_revision() {
    let mut renderer = Renderer::new(MeshCache::new("."));
    let (a, _) = fixture(0.25);
    let (b, _) = fixture(0.75);
    assert_eq!(a.revision(), b.revision());
    let first = renderer.prepared_list(&a, [0.0; 3], None, None).unwrap();
    let next = renderer.prepared_list(&b, [0.0; 3], None, None).unwrap();
    assert_ne!(first.items[0].color, next.items[0].color);
}

#[test]
fn scene_flags_never_poison_the_static_batch_or_keep_a_hidden_shadow_caster() {
    let mut renderer = Renderer::new(MeshCache::new("."));
    let (world, key) = fixture(0.2);
    let id = world.entity(key).unwrap();
    let hidden = std::collections::HashSet::from([id]);
    for show in [true, false, true, false, true] {
        let list = renderer
            .prepared_list(&world, [0.; 3], None, (!show).then_some(&hidden))
            .unwrap();
        assert_eq!(list.len(), usize::from(show));
        assert_eq!(renderer.static_draw_cache.is_some(), show);
    }
}

#[test]
fn rigid_refresh_matches_rebuild_after_motion_and_structural_edits() {
    use xgc_world::Transform;
    let mut world = World::new();
    let mut keys = Vec::new();
    for i in 0..8_601 {
        let local = Transform {
            position: [i as f32, 0.0, 0.0],
            ..Transform::default()
        };
        let global = GlobalTransform::default();
        let mesh = MeshRenderer {
            model: if i % 37 == 0 {
                String::new()
            } else {
                "builtin://cube".into()
            },
        };
        let key = if i % 2 == 0 {
            world.spawn((local, global, mesh))
        } else {
            world.spawn((local, global, mesh, Material::default()))
        };
        keys.push(key);
    }
    assert!(world.try_write_root_globals());
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer.set_parallel_threads(4).unwrap();
    let verify = |renderer: &mut Renderer, world: &World, refreshed| {
        let list = renderer.prepared_list(world, [0.0; 3], None, None).unwrap();
        let cache = renderer.static_draw_cache.as_ref().unwrap();
        assert_eq!(!cache.rows.is_empty(), refreshed);
        if refreshed {
            use crate::instanced::stream::{BASIS_BYTES, POSITION_BYTES};
            let (positions, bases) = cache.instances.split_at(list.len() * POSITION_BYTES);
            for ((item, position), basis) in list
                .items
                .iter()
                .zip(positions.chunks_exact(POSITION_BYTES))
                .zip(bases.chunks_exact(BASIS_BYTES))
            {
                let expected: Vec<_> = item.transform[12..]
                    .iter()
                    .chain(&item.transform[..12])
                    .chain(&item.color)
                    .chain(&[item.metallic, item.roughness, 0., 0.])
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
                assert_eq!(position, &expected[..POSITION_BYTES]);
                assert_eq!(basis, &expected[POSITION_BYTES..]);
            }
        }
        let mut reference = Renderer::new(MeshCache::new("."));
        let expected = reference
            .prepared_list(world, [0.0; 3], None, None)
            .unwrap();
        assert!(list == expected);
        assert_eq!(
            renderer.visibility.scene_bounds(),
            reference.visibility.scene_bounds()
        );
        assert!(cache.bounds.is_none());
        let generation = renderer.static_generation;
        let again = renderer.prepared_list(world, [2.0; 3], None, None).unwrap();
        assert!(Arc::ptr_eq(&list, &again));
        assert_eq!(generation, renderer.static_generation);
    };
    verify(&mut renderer, &world, false);
    for i in [17, 8199] {
        let generation = renderer.static_generation;
        renderer.static_draw_cache.as_mut().unwrap().bounds = Some(crate::shot::Bounds::EMPTY);
        let tr = world.get_mut::<Transform>(keys[i]).unwrap();
        tr.position = [0.0, i as f32, -100.0];
        tr.rotation = [0.0, 0.6, 0.0, 0.8];
        tr.scale = [2.0, -3.0, 0.5];
        assert!(world.try_write_root_globals());
        verify(&mut renderer, &world, true);
        assert_ne!(generation, renderer.static_generation);
    }
    // 不能靠上帧世界盒反推局部盒。极远处的浮点间隔大于物体，移回原地后仍要精确。
    for x in [1.0e18, 0.125, -0.0] {
        world.get_mut::<Transform>(keys[17]).unwrap().position[0] = x;
        assert!(world.try_write_root_globals());
        verify(&mut renderer, &world, true);
    }
    world.get_mut::<Transform>(keys[8199]).unwrap().scale[1] = -0.25;
    assert!(world.try_write_root_globals());
    verify(&mut renderer, &world, true);
    world.get_mut::<Material>(keys[3]).unwrap().base_color[1] = 0.125;
    verify(&mut renderer, &world, false);
    renderer.set_parallel_threads(1).unwrap();
    world.for_each_mut::<GlobalTransform>(|_, tr| tr.position[2] += 1.0);
    verify(&mut renderer, &world, true);
    assert!(world.despawn(keys[5]));
    verify(&mut renderer, &world, false);
    world.get_mut::<MeshRenderer>(keys[0]).unwrap().model = "builtin://cube".into();
    verify(&mut renderer, &world, false);
    let snapshot = renderer
        .prepared_list(&world, [0.0; 3], None, None)
        .unwrap();
    world.get_mut::<GlobalTransform>(keys[0]).unwrap().position[1] = 1234.0;
    verify(&mut renderer, &world, false);
    assert_ne!(snapshot.items[0].transform[13], 1234.0);
}
