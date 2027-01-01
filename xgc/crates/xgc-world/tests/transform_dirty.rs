//! 逐键写入的首次触碰顺序、同槽新实体与整列标脏互不覆盖。
use xgc_reflect::{Component, Value};
use xgc_world::{Transform, World};

#[test]
fn first_touch_order_survives_batch_writes_and_slot_reuse() {
    let mut world = World::new();
    let keys: Vec<_> = (0..1025)
        .map(|_| world.spawn((Transform::default(),)))
        .collect();
    let ids: Vec<_> = keys.iter().map(|&k| world.entity(k).unwrap()).collect();
    let mut dirty = vec![keys[1]];
    world.get_mut::<Transform>(keys[63]).unwrap();
    world
        .set_field(ids[64], Transform::ID, "position", &Value::Vec3([1.; 3]))
        .unwrap();
    assert!(world
        .try_apply_batch_vec3(
            &[ids[1024], ids[64], ids[0], ids[63]],
            Transform::ID,
            "position",
            &[[2.; 3]; 4],
        )
        .unwrap());
    let saved = world.capture_entity(ids[63]).unwrap();
    assert!(world.despawn(keys[63]));
    world.restore_entity(saved).unwrap();
    let replacement = world.key(ids[63]).unwrap();
    assert_eq!(replacement.index(), keys[63].index());
    assert_ne!(replacement, keys[63]);
    assert!(world.get_mut::<Transform>(keys[63]).is_none());
    world.get_mut::<Transform>(replacement).unwrap();
    world.get_mut::<Transform>(keys[0]).unwrap();
    assert!(!world.take_hierarchy_transform_dirty(&mut dirty));
    assert_eq!(
        dirty,
        [keys[63], keys[64], keys[1024], keys[0], replacement]
    );

    for key in [keys[64], keys[1024], keys[0], replacement] {
        world.get_mut::<Transform>(key).unwrap();
    }
    world.for_each_mut::<Transform>(|_, tr| tr.scale = [3.; 3]);
    assert!(world.take_hierarchy_transform_dirty(&mut dirty));
    assert_eq!(dirty, [keys[64], keys[1024], keys[0], replacement]);
    assert!(!world.take_hierarchy_transform_dirty(&mut dirty));
    assert!(dirty.is_empty());
}

#[test]
fn dense_and_sparse_frames_share_no_stale_marks() {
    let mut world = World::new();
    let mut keys: Vec<_> = (0..4097)
        .map(|_| world.spawn((Transform::default(),)))
        .collect();
    let mut dirty = Vec::new();
    for len in [4097, 1, 3, 65, 64, 4097, 0, 4097] {
        keys.rotate_right(64);
        for _ in 0..2 {
            for &key in &keys[..len] {
                world.get_mut::<Transform>(key).unwrap().position[0] += 1.;
            }
        }
        assert!(!world.take_hierarchy_transform_dirty(&mut dirty));
        assert_eq!(dirty, &keys[..len]);
    }
}

/// 同一世界从稀疏改动到全员移动。逐帧确认脏键、次序和实际位置，校验不计时。
#[test]
#[ignore = "独占 CPU，Release 对照局部变换写入与脏键取出"]
fn measure_transform_queue() {
    use std::time::Instant;
    use xgc_world::GlobalTransform;
    if cfg!(debug_assertions) {
        panic!("必须使用 Release");
    }
    const COUNT: usize = 175000;
    let mut world = World::new();
    let keys: Vec<_> = (0..COUNT)
        .map(|_| world.spawn((Transform::default(), GlobalTransform::default())))
        .collect();
    let mut dirty = Vec::new();
    for count in [32, 2048, 4096, COUNT] {
        let changed: Vec<_> = (0..count).map(|i| keys[i * COUNT / count]).collect();
        let mut samples = Vec::with_capacity(100);
        for step in 0..124 {
            let start = Instant::now();
            for (i, &key) in changed.iter().enumerate() {
                world.get_mut::<Transform>(key).unwrap().position[1] = (i + step) as f32;
            }
            let written = Instant::now();
            let all = world.take_hierarchy_transform_dirty(&mut dirty);
            let drained = Instant::now();
            if step >= 24 {
                samples.push([(written - start).as_nanos(), (drained - written).as_nanos()]);
            }
            assert!(!all);
            assert_eq!(dirty, changed);
            let i = step * 101 % count;
            assert_eq!(
                world.get::<Transform>(changed[i]).unwrap().position[1],
                (i + step) as f32
            );
        }
        println!(
            "DIRTY {}",
            serde_json::json!({"count": count, "ns": samples})
        );
    }
}
