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
fn static_list_survives_camera_motion_but_not_selection() {
    let mut renderer = Renderer::new(MeshCache::new("."));
    let (mut world, key) = fixture(0.2);
    let camera = world.spawn((GlobalTransform::default(), xgc_world::Camera::default()));
    let first = renderer.prepared_list(&world, [0.0; 3], None).unwrap();
    *world.get_mut::<GlobalTransform>(camera).unwrap() = GlobalTransform::default();
    let moved = renderer.prepared_list(&world, [1.0; 3], None).unwrap();
    assert!(Arc::ptr_eq(&first, &moved));
    let selected = renderer
        .prepared_list(&world, [1.0; 3], world.entity(key))
        .unwrap();
    assert_ne!(moved.items[0].color, selected.items[0].color);
}

#[test]
fn static_list_observes_typed_and_bulk_writes() {
    let mut renderer = Renderer::new(MeshCache::new("."));
    let (mut world, key) = fixture(0.25);
    let first = renderer.prepared_list(&world, [0.0; 3], None).unwrap();
    world.get_mut::<Material>(key).unwrap().base_color[0] = 0.75;
    let changed = renderer.prepared_list(&world, [0.0; 3], None).unwrap();
    assert_ne!(first.items[0].color, changed.items[0].color);
    world.for_each2_mut::<GlobalTransform, Material>(|_, tr, _| {
        *tr = GlobalTransform::from_local(&xgc_world::Transform {
            position: [1.0; 3],
            ..xgc_world::Transform::default()
        });
    });
    let moved = renderer.prepared_list(&world, [0.0; 3], None).unwrap();
    assert_ne!(changed.items[0].transform, moved.items[0].transform);
    world.get_mut::<MeshRenderer>(key).unwrap().model.clear();
    assert!(renderer
        .prepared_list(&world, [0.0; 3], None)
        .unwrap()
        .is_empty());
}

#[test]
fn static_list_is_local_to_one_world_even_at_equal_revision() {
    let mut renderer = Renderer::new(MeshCache::new("."));
    let (a, _) = fixture(0.25);
    let (b, _) = fixture(0.75);
    assert_eq!(a.revision(), b.revision());
    let first = renderer.prepared_list(&a, [0.0; 3], None).unwrap();
    let next = renderer.prepared_list(&b, [0.0; 3], None).unwrap();
    assert_ne!(first.items[0].color, next.items[0].color);
}
