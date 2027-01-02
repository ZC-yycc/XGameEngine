//! 单独测实窗网格里相机移动、全部实体移动两种负载的层级耗时。
mod support;

use std::time::Instant;
use xgc_sim::{HierarchySystem, System, FIXED_DT};
use xgc_world::{Camera, GlobalTransform, Material, MeshRenderer, Transform, World};

#[test]
#[ignore = "需使用 Release 并串行运行"]
fn hierarchy_grid() {
    assert!(!std::hint::black_box(cfg!(debug_assertions)));
    // 每隔一段留一个没有派生列的实体。最后一档按释放顺序复用槽位，持久 ID 与槽位反序。
    for (count, moving, gap, reuse) in [
        (100_000, false, 0, false),
        (50_000, true, 0, false),
        (175_000, false, 0, false),
        (175_000, true, 0, false),
        (175_000, true, 256, false),
        (50_000, true, 1, false),
        (50_000, true, 0, true),
    ] {
        let mut world = World::new();
        let eye = world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            Camera::default(),
        ));
        if reuse {
            let old: Vec<_> = (0..count)
                .map(|_| world.spawn((Transform::default(),)))
                .collect();
            for key in old {
                assert!(world.despawn(key));
            }
        }
        let mut skipped = Vec::new();
        let mut keys = Vec::with_capacity(count);
        for i in 0..count {
            if gap > 0 && i % gap == 0 {
                let key = world.spawn((Transform::default(),));
                skipped.push((world.entity(key).unwrap(), world.revision()));
            }
            keys.push(world.spawn((
                Transform {
                    position: [i as f32, 0.0, 0.0],
                    scale: [0.72; 3],
                    ..Default::default()
                },
                GlobalTransform::default(),
                MeshRenderer {
                    model: "builtin://cube".into(),
                },
                Material::default(),
            )));
        }
        let mut hierarchy = HierarchySystem::default();
        let mut samples = [0; 100];
        let mut changes = 0;
        let mut cold = 0;
        for frame in 0..24 + samples.len() {
            world.get_mut::<Transform>(eye).unwrap().position[0] = frame as f32;
            let previous = world.archetype_versions::<MeshRenderer>().next().unwrap();
            if moving {
                for &key in &keys {
                    world.get_mut::<Transform>(key).unwrap().position[1] = frame as f32;
                }
            }
            let revision = world.revision();
            support::reset_counter();
            let start = Instant::now();
            hierarchy.run(&mut world, FIXED_DT);
            let ns = start.elapsed().as_nanos();
            if frame == 0 {
                cold = ns;
            }
            if frame >= 24 {
                assert_eq!(support::snapshot(), Some((0, 0)));
                samples[frame - 24] = ns;
                changes += usize::from(
                    world.archetype_versions::<MeshRenderer>().next() != Some(previous),
                );
            }
            assert_eq!(world.revision(), revision + 3 * (count as u64 + 1));
            assert_eq!(
                world.get::<GlobalTransform>(eye).unwrap().position[0],
                frame as f32
            );
            let mut seen = 0;
            world.for_each2::<MeshRenderer, GlobalTransform>(|key, _, pose| {
                assert_eq!(key, keys[seen]);
                assert_eq!(
                    pose.position,
                    [seen as f32, if moving { frame as f32 } else { 0.0 }, 0.0]
                );
                seen += 1;
            });
            assert_eq!(seen, count);
        }
        assert_eq!(changes, if moving { samples.len() } else { 0 });
        let base = world.revision() - 3 * (count as u64 + 1);
        for (i, key) in std::iter::once(eye).chain(keys).enumerate() {
            let id = world.entity(key).unwrap();
            assert_eq!(world.entity_revision(id), Some(base + 3 * (i as u64 + 1)));
            if reuse && i > 0 {
                assert_eq!(key.index() as usize, count - i + 1);
            }
        }
        for (id, rev) in skipped {
            assert_eq!(world.entity_revision(id), Some(rev));
        }
        let hash = world.state_hash();
        eprintln!(
            "grid count={count} moving={moving} gap={gap} reuse={reuse} changes={changes} hash={hash:016x} cold={cold} ns={samples:?}"
        );
    }
}
