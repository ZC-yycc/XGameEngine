//! M5 批脚本分发。计时覆盖完整脚本帧，逐行核对放在各帧计时之外。

mod support;

use std::time::{Duration, Instant};
use xgc_script::ScriptRuntime;
use xgc_world::{Script, Transform, World};

const COUNT: usize = 10_000;
const FRAMES: u32 = 16;
const SOURCE: &str = r#"
local tick = 0
return { update = function(batch)
    assert(batch:len() == 10000)
    tick = tick + 1
    batch:set_vec3_formula("core.transform.position",
        "linear", tick, 1, 0,
        "constant", -tick, 0, 0,
        "modulo", tick * 2, 1, 17)
end }
"#;

#[test]
#[ignore = "M5 计时需使用 Release 并串行运行"]
fn script_dispatch_10k() {
    if cfg!(debug_assertions) {
        panic!("必须使用 Release");
    }
    let root = support::script_dir("dispatch");
    let path = root.join("dispatch.lua");
    std::fs::write(&path, SOURCE).unwrap();
    let mut world = World::new();
    let mut runtime = ScriptRuntime::new(&root);
    let mut rows = Vec::with_capacity(COUNT);
    for _ in 0..COUNT {
        let key = world.spawn((
            Transform::default(),
            Script {
                paths: vec!["dispatch.lua".into()],
            },
        ));
        rows.push((key, world.entity(key).unwrap()));
    }
    let initial = world.revision();
    let mut frame = 0;
    let mut dirty = Vec::new();
    world.take_hierarchy_transform_dirty(&mut dirty);
    let mut step = || {
        frame += 1;
        let start = Instant::now();
        runtime.run_frame(&mut world, 1.0 / 60.0);
        let elapsed = start.elapsed();

        assert_eq!(runtime.take_error(), None);
        let revision = initial + frame;
        assert_eq!(world.revision(), revision);
        assert!(!world.take_hierarchy_transform_dirty(&mut dirty));
        assert_eq!(dirty.len(), COUNT);
        let tick = frame as f32;
        for (i, &(key, id)) in rows.iter().enumerate() {
            assert_eq!(world.entity_revision(id), Some(revision));
            assert_eq!(
                world.get::<Transform>(key).unwrap().position,
                [i as f32 + tick, -tick, (i % 17) as f32 + 2.0 * tick]
            );
        }
        elapsed
    };
    // 首次读取、编译和挂载计入冷启动验收，微基准只取稳态帧。
    for _ in 0..32 {
        step();
    }
    let mut samples = [Duration::ZERO; 9];
    for elapsed in &mut samples {
        for _ in 0..FRAMES {
            *elapsed += step();
        }
        *elapsed /= FRAMES;
    }
    assert_eq!(world.len(), COUNT);
    assert_eq!(runtime.entity_count(), COUNT);
    assert_eq!(runtime.script_count(), COUNT);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(root).unwrap();
    samples.sort_unstable();
    assert!(!samples[0].is_zero());
    eprintln!(
        "M5 script_dispatch_10k entities={COUNT} mounts={COUNT} frames={FRAMES} writes={} median={:?} min={:?} max={:?} samples={samples:?}",
        COUNT * FRAMES as usize, samples[4], samples[0], samples[8]
    );
}
