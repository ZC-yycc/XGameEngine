//! 持久化快照有完整的覆盖开关。用户主动赋值与恢复快照使用不同语义。
use xgc_reflect::{Component, Value};
use xgc_world::{Material, World};

#[test]
fn material_snapshot_keeps_explicit_override_flags_in_any_order() {
    let mut source = World::new();
    let original = Material {
        metallic: 0.8,
        roughness: 0.2,
        ..Default::default()
    };
    let key = source.spawn((original.clone(),));
    let id = source.entity(key).unwrap();
    let mut data = source.world_data();
    data.entities[0].components[0].fields.reverse();
    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    let restored = world.get_mut::<Material>(world.key(id).unwrap()).unwrap();
    assert_eq!(*restored, original);
    restored.set_field("metallic", &Value::F64(0.7)).unwrap();
    assert!(restored.metallic_override && !restored.roughness_override);
    restored.set_field("roughness", &Value::F64(0.65)).unwrap();
    assert!(restored.roughness_override);
}
