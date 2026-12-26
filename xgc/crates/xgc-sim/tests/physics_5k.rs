//! M5 动态盒单步。S2 落地后的睡眠帧不能代替持续运动时的求解与写回。

use std::time::{Duration, Instant};
use xgc_sim::{RapierWorld, FIXED_DT};
use xgc_world::{BodyKind, PhysicsBody, Transform, Velocity, World};

const BOXES: usize = 5_000;
const WARMUP: u64 = 16;

#[test]
#[ignore = "M5 计时需使用 Release 并串行运行"]
fn physics_5k() {
    if cfg!(debug_assertions) {
        panic!("必须使用 Release");
    }
    let mut world = World::new();
    let mut physics = RapierWorld::new();
    let mut rows = Vec::with_capacity(BOXES);
    for i in 0..BOXES {
        let position = [
            (i % 100) as f32 * 3.0,
            20.0 + (i % 7) as f32,
            (i / 100) as f32 * 3.0,
        ];
        let key = world.spawn((
            Transform {
                position,
                ..Transform::default()
            },
            Velocity::default(),
            PhysicsBody {
                shape: "cuboid".into(),
                ..PhysicsBody::default()
            },
        ));
        rows.push((key, position));
    }

    let mut dirty = Vec::new();
    world.take_hierarchy_transform_dirty(&mut dirty);
    let mut samples = [Duration::ZERO; 9];
    for step in 1..=WARMUP + samples.len() as u64 {
        world.clear_collision_events();
        let start = Instant::now();
        physics.step(&mut world, FIXED_DT);
        let elapsed = start.elapsed();
        if step > WARMUP {
            samples[(step - WARMUP - 1) as usize] = elapsed;
        }
        // 逐行核对速度与位移，避免把睡眠、漏建体或只写回一部分刚体计作完成。
        assert_eq!(physics.pipeline_step_count(), step);
        assert_eq!(physics.pipeline_skip_count(), 0);
        assert_eq!(physics.rebuild_count(), 1);
        assert_eq!(physics.body_patch_count(), 0);
        assert!(world.physics_sleeping().is_empty());
        assert!(world.collision_events().is_empty());
        assert!(!world.take_hierarchy_transform_dirty(&mut dirty));
        assert_eq!(dirty.len(), BOXES);
        for (key, previous) in &mut rows {
            let position = world.get::<Transform>(*key).unwrap().position;
            let [vx, vy, vz] = world.get::<Velocity>(*key).unwrap().linear;
            assert_eq!(
                [position[0], position[2], vx, vz],
                [previous[0], previous[2], 0.0, 0.0]
            );
            assert!((vy + 9.81 * FIXED_DT * step as f32).abs() < 0.0001);
            assert!(position[1] < previous[1]);
            *previous = position;
        }
    }
    assert_eq!(world.len(), BOXES);
    for (key, _) in rows {
        let body = world.get::<PhysicsBody>(key).unwrap();
        assert_eq!(body.kind(), BodyKind::Dynamic);
        assert_eq!(body.shape, "cuboid");
    }
    samples.sort_unstable();
    assert!(!samples[0].is_zero());
    eprintln!(
        "M5 physics_5k dynamic={BOXES} awake={BOXES} steps={} skips={} median={:?} min={:?} max={:?} samples={samples:?}",
        physics.pipeline_step_count(), physics.pipeline_skip_count(), samples[4], samples[0], samples[8]
    );
}
