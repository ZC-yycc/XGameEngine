//! M5 公开命令事务。计时包含规划、写入、生成逆命令和提交版本。

use std::time::{Duration, Instant};
use xgc_reflect::{Component, Value};
use xgc_world::{Command, Transform, Velocity, World};

#[test]
#[ignore = "M5 计时需使用 Release 并串行运行"]
fn command_10k() {
    if cfg!(debug_assertions) {
        panic!("必须使用 Release");
    }
    const COUNT: usize = 10_000;
    let mut world = World::new();
    let rows: Vec<_> = (0..COUNT)
        .map(|i| {
            let key = world.spawn((Transform::default(), Velocity::default()));
            (key, world.entity(key).unwrap(), [i as f32 + 1.0, -1.0, 2.0])
        })
        .collect();
    assert_eq!(world.len(), COUNT);
    let original = world.state_hash();
    let mut dirty = Vec::new();
    let mut measure = || {
        // 上轮撤销也会标脏。每轮从干净的层级开始，不能省掉一万次登记。
        world.take_hierarchy_transform_dirty(&mut dirty);
        let revision = world.revision();
        let commands = rows
            .iter()
            .map(|&(_, entity, position)| Command::SetField {
                entity,
                component: Transform::ID,
                field: "position".into(),
                value: Value::Vec3(position.map(f64::from)),
            })
            .collect();

        let start = Instant::now();
        let plan = world.plan(commands);
        let applied = world.apply(&plan).unwrap();
        let elapsed = start.elapsed();

        assert_eq!(plan.len(), COUNT);
        assert_eq!(applied.inverse.len(), COUNT);
        assert_eq!(applied.revision, revision + 1);
        assert_ne!(world.state_hash(), original);
        assert!(!world.take_hierarchy_transform_dirty(&mut dirty));
        assert_eq!(dirty.len(), COUNT);
        for &(key, id, position) in &rows {
            assert_eq!(world.entity_revision(id), Some(revision + 1));
            assert_eq!(world.get::<Transform>(key).unwrap().position, position);
        }
        assert_eq!(world.revert(&applied).unwrap(), revision + 2);
        assert_eq!(world.state_hash(), original);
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
        "M5 command_10k entities={COUNT} commands={COUNT} inverses={COUNT} median={:?} min={:?} max={:?} samples={samples:?}",
        samples[4], samples[0], samples[8]
    );
}
