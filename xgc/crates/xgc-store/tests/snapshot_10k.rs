//! M5 二进制快照。必须从运行中的世界开始计时，不能预先投影成文档。

use std::time::{Duration, Instant};
use xgc_store::{encode_world, restore_world_binary};
use xgc_world::{ComponentData, EntityData, Name, Transform, Velocity, World, WorldData};

#[test]
#[ignore = "M5 计时需使用 Release 并串行运行"]
fn snapshot_10k() {
    if cfg!(debug_assertions) {
        panic!("必须使用 Release");
    }
    const COUNT: usize = 10_000;
    let mut world = World::new();
    let mut expected = WorldData::default();
    let mut last = None;
    for i in 0..COUNT {
        let transform = Transform {
            position: [i as f32, -0.0, 2.0],
            ..Default::default()
        };
        let velocity = Velocity {
            linear: [1.0, (i % 17) as f32, -1.0],
        };
        let name = Name {
            value: format!("entity_{i:04}"),
        };
        // 用类型化输入独立构造预期字段，防止导出和恢复一起漏列而误过。
        let components = vec![
            ComponentData::from_component(&transform),
            ComponentData::from_component(&velocity),
            ComponentData::from_component(&name),
        ];
        let key = world.spawn((name, velocity, transform));
        expected.entities.push(EntityData {
            id: world.entity(key).unwrap(),
            revision: world.revision(),
            components,
        });
        last = Some(key);
    }
    expected.revision = world.revision();
    expected.next_id = world.next_entity_id().raw();
    assert_eq!(world.len(), COUNT);
    let key = last.unwrap();
    let first = encode_world(&expected).unwrap();
    let mut changed = false;
    let mut measure = || {
        // 类型化写入不改变修订号，交替改变末行防止测到上一轮的快照。
        changed = !changed;
        let velocity = world.get_mut::<Velocity>(key).unwrap();
        velocity.linear[0] = if changed { 2.0 } else { 1.0 };
        expected.entities.last_mut().unwrap().components[1] =
            ComponentData::from_component(velocity);
        let reference = encode_world(&expected).unwrap();
        assert_eq!(reference != first, changed);

        let start = Instant::now();
        let bytes = encode_world(&world.world_data()).unwrap();
        let elapsed = start.elapsed();

        assert!(bytes == reference);
        let mut restored = World::new();
        restore_world_binary(&mut restored, &bytes).unwrap();
        assert_eq!(restored.len(), COUNT);
        assert_eq!(restored.state_hash(), world.state_hash());
        let data = restored.world_data();
        assert_eq!(data.revision, expected.revision);
        assert_eq!(data.next_id, expected.next_id);
        assert_eq!(data.environment, expected.environment);
        assert_eq!(data.entities.len(), COUNT);
        for (row, source) in data.entities.iter().zip(&expected.entities) {
            assert_eq!(row, source);
        }
        elapsed
    };
    for _ in 0..2 {
        measure();
    }
    let mut samples = [Duration::ZERO; 9];
    for sample in &mut samples {
        *sample = measure();
    }
    samples.sort_unstable();
    assert!(!samples[0].is_zero());
    eprintln!(
        "M5 snapshot_10k entities={COUNT} components={} bytes={} median={:?} min={:?} max={:?} samples={samples:?}",
        COUNT * 3, first.len(), samples[4], samples[0], samples[8]
    );
}
