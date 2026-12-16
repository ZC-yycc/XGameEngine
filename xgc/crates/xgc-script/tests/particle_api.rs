//! 旧脚本粒子 API：发射读取 / 开关 / 速率与同帧爆发累加。
//!
//! 断言了旧端语义：没挂 `particle.emitter` 的设置与爆发静默 no-op，
//! `xgc.add` 同帧补上的组件下一帧才可见，爆发不受发射开关影响。

use std::path::{Path, PathBuf};

use xgc_base::EntityId;
use xgc_script::ScriptRuntime;
use xgc_world::{Name, ParticleEmitter, Script, World};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_lua_particle_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_script(dir: &Path, source: &str) {
    std::fs::write(dir.join("test.lua"), source).unwrap();
}

fn entity_id(world: &World, name: &str) -> EntityId {
    let mut found = None;
    world.for_each::<Name>(|key, value| {
        if value.value == name {
            found = Some(key);
        }
    });
    let key = found.unwrap_or_else(|| panic!("世界里没有叫 {name} 的实体"));
    world.entity(key).unwrap()
}

#[test]
fn particle_api_keeps_missing_component_noops_and_accumulates_bursts() {
    let dir = temp_dir("controls");
    write_script(
        &dir,
        r#"local frame = 0
function update(ctx)
    local name = entity_name(ctx, self_id(ctx))
    local me = self_id(ctx)
    frame = frame + 1
    if name == "emitter" then
        if frame == 1 then
            assert(particle_emitting(ctx, me) == true)
            set_particle_emitting(ctx, me, false)
            assert(particle_emitting(ctx, me) == false)
            set_particle_rate(ctx, me, 123.5)
            particle_burst(ctx, me, 3)
            particle_burst(ctx, me, 4)
            particle_burst(ctx, me, 0)
            particle_burst(ctx, me, -2)

            local missing = 9999
            assert(particle_emitting(ctx, missing) == false)
            set_particle_emitting(ctx, missing, true)
            set_particle_rate(ctx, missing, 10)
            particle_burst(ctx, missing, 5)
        end
    elseif name == "high" then
        set_particle_rate(ctx, me, 1.0e9)
    elseif name == "low" then
        set_particle_rate(ctx, me, -5)
    elseif name == "nan" then
        set_particle_rate(ctx, me, 0/0)
    elseif name == "plain" then
        assert(particle_emitting(ctx, me) == false)
        set_particle_emitting(ctx, me, true)
        set_particle_rate(ctx, me, 10)
        particle_burst(ctx, me, 5)
    elseif name == "added" then
        if frame == 1 then
            xgc.add(me, "particle.emitter")
            assert(particle_emitting(ctx, me) == false)
            set_particle_emitting(ctx, me, false)
            particle_burst(ctx, me, 5)
        else
            assert(particle_emitting(ctx, me) == true)
            set_particle_emitting(ctx, me, false)
            assert(particle_emitting(ctx, me) == false)
        end
    end
end
"#,
    );
    let mut world = World::new();
    for (name, emitter) in [
        (
            "emitter",
            Some(ParticleEmitter {
                emitting: true,
                rate: 60.0,
                ..Default::default()
            }),
        ),
        (
            "high",
            Some(ParticleEmitter {
                rate: 60.0,
                ..Default::default()
            }),
        ),
        (
            "low",
            Some(ParticleEmitter {
                rate: 60.0,
                ..Default::default()
            }),
        ),
        (
            "nan",
            Some(ParticleEmitter {
                rate: 60.0,
                ..Default::default()
            }),
        ),
        ("plain", None),
        ("added", None),
    ] {
        if let Some(emitter) = emitter {
            world.spawn((
                Name { value: name.into() },
                emitter,
                Script {
                    paths: vec!["test.lua".into()],
                },
            ));
        } else {
            world.spawn((
                Name { value: name.into() },
                Script {
                    paths: vec!["test.lua".into()],
                },
            ));
        }
    }

    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");

    let emitter_id = entity_id(&world, "emitter");
    let emitter_key = world.key(emitter_id).unwrap();
    let emitter = world.get::<ParticleEmitter>(emitter_key).unwrap();
    assert!(!emitter.emitting);
    assert_eq!(emitter.rate, 123.5);
    assert_eq!(
        world
            .get::<ParticleEmitter>(world.key(entity_id(&world, "high")).unwrap())
            .unwrap()
            .rate,
        100_000.0
    );
    assert_eq!(
        world
            .get::<ParticleEmitter>(world.key(entity_id(&world, "low")).unwrap())
            .unwrap()
            .rate,
        0.0
    );
    assert_eq!(
        world
            .get::<ParticleEmitter>(world.key(entity_id(&world, "nan")).unwrap())
            .unwrap()
            .rate,
        0.0
    );
    assert!(world
        .get::<ParticleEmitter>(world.key(entity_id(&world, "plain")).unwrap())
        .is_none());
    assert!(world
        .get::<ParticleEmitter>(world.key(entity_id(&world, "added")).unwrap())
        .is_some());

    let bursts = runtime.take_particle_bursts();
    let total: u32 = bursts
        .iter()
        .filter(|(id, _)| *id == emitter_id)
        .map(|(_, count)| *count)
        .sum();
    assert_eq!(total, 7, "同帧多次爆发累加，零与负数被忽略");
    assert!(
        bursts.iter().all(|(id, _)| *id == emitter_id),
        "无组件实体与新补组件实体都不应登记爆发：{bursts:?}"
    );
    assert!(runtime.take_particle_bursts().is_empty());

    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");
    let added_key = world.key(entity_id(&world, "added")).unwrap();
    assert!(!world.get::<ParticleEmitter>(added_key).unwrap().emitting);
    assert!(runtime.take_particle_bursts().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
