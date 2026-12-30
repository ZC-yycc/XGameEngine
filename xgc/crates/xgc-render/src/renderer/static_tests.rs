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
