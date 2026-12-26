//! M5 无脏数据的状态哈希。单次读取可能短于系统计时精度，成批测量后折算。

use std::hint::black_box;
use std::time::Instant;
use xgc_world::{Transform, Velocity, World};

#[test]
#[ignore = "M5 计时需使用 Release 并串行运行"]
fn hash_100k() {
    if cfg!(debug_assertions) {
        panic!("必须使用 Release");
    }
    const COUNT: usize = 100_000;
    let mut world = World::new();
    let mut last = None;
    for i in 0..COUNT {
        last = Some(world.spawn((
            Transform {
                position: [i as f32, 1.0, -1.0],
                ..Transform::default()
            },
            Velocity {
                linear: [1.0, 0.0, 0.0],
            },
        )));
    }
    assert_eq!(world.len(), COUNT);
    let key = last.unwrap();
    let original = world.state_hash();
    let revision = world.revision();
    world.get_mut::<Velocity>(key).unwrap().linear[0] = 2.0;
    assert_eq!(world.revision(), revision);
    let modified = world.state_hash();
    assert_eq!(original, 0xe1a6_b7aa_b1ec_4865);
    assert_eq!(modified, 0xfd36_b7aa_b1ec_4865);
    world.get_mut::<Velocity>(key).unwrap().linear[0] = 1.0;
    assert_eq!(world.state_hash(), original);

    let measure = |count: u64| {
        let mut result = 0u64;
        let start = Instant::now();
        for _ in 0..count {
            result = result.wrapping_add(black_box(black_box(&world).state_hash()));
        }
        let elapsed = start.elapsed().as_nanos();
        assert_eq!(result, original.wrapping_mul(count));
        elapsed
    };
    // 旧实现一次就超过 1 ms。让两边的计时窗口均足以覆盖系统时钟粒度。
    let mut reads = 1u64;
    while measure(reads) < 1_000_000 && reads < 1 << 20 {
        reads *= 2;
    }
    let mut samples = [0; 9];
    for elapsed in &mut samples {
        *elapsed = measure(reads);
    }
    samples.sort_unstable();
    assert!(samples[0] > 0);
    // 另量每次改变最后一个组件后真正重算的成本，避免把命中耗时解释为整表扫描。
    let mut dirty = [0; 9];
    for (i, elapsed) in dirty.iter_mut().enumerate() {
        let changed = i % 2 == 0;
        world.get_mut::<Velocity>(key).unwrap().linear[0] = if changed { 2.0 } else { 1.0 };
        let start = Instant::now();
        let hash = black_box(black_box(&world).state_hash());
        *elapsed = start.elapsed().as_nanos();
        assert_eq!(hash, if changed { modified } else { original });
    }
    dirty.sort_unstable();
    assert!(dirty[0] > 0);
    eprintln!(
        "M5 hash_100k entities={COUNT} original={original:016x} modified={modified:016x} reads={reads} samples_ns={samples:?} dirty_ns={dirty:?}"
    );
}
