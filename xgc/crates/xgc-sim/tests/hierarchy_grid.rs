//! 单独测实窗网格里相机移动、全部实体移动两种负载的层级耗时。
mod support;

use std::time::Instant;
use xgc_sim::{HierarchySystem, System, FIXED_DT};
use xgc_world::{Camera, GlobalTransform, Material, MeshRenderer, Transform, World};

#[test]
#[ignore = "需使用 Release 并串行运行"]
fn hierarchy_grid() {
    assert!(!std::hint::black_box(cfg!(debug_assertions)));
    for moving in [false, true] {
        let mut world = World::new();
        let eye = world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            Camera::default(),
        ));
        let count = if moving { 50_000 } else { 100_000 };
        let mut keys = Vec::with_capacity(count);
        for i in 0..count {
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
        let hash = world.state_hash();
        eprintln!(
            "grid count={count} moving={moving} changes={changes} hash={hash:016x} ns={samples:?}"
        );
    }
}
