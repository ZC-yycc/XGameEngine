//! 旧脚本粒子爆发经宿主结算：脚本请求在粒子推进前进入系统。
//!
//! 同帧多次 `particle_burst` 必须累加，而发射关闭时爆发仍然生效；
//! 下一帧没有新爆发时只保留已有粒子，不重复补发。

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_host::{asset_paths, ScriptedRunner};
use xgc_world::{GlobalTransform, ParticleEmitter, Script, Transform, World};

struct Assets(PathBuf);

impl Drop for Assets {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn script_particle_burst_reaches_host_particle_system_once() {
    let root = Assets(std::env::temp_dir().join(format!(
        "xgc_particle_script_{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    fs::create_dir_all(&root.0).unwrap();
    fs::write(
        root.0.join("burst.lua"),
        r#"
local fired = false
function update(ctx)
    if fired then
        return
    end
    fired = true
    local id = self_id(ctx)
    particle_burst(ctx, id, 3)
    particle_burst(ctx, id, 4)
    set_particle_rate(ctx, id, 0)
end
"#,
    )
    .unwrap();

    let mut world = World::new();
    world.spawn((
        Transform::default(),
        GlobalTransform::default(),
        ParticleEmitter {
            emitting: false,
            rate: 60.0,
            max_particles: 16,
            lifetime: [10.0, 10.0],
            ..Default::default()
        },
        Script {
            paths: vec!["burst.lua".into()],
        },
    ));
    let (mut runner, _) = ScriptedRunner::with_assets(world, asset_paths(Some(&root.0), &[]));
    assert_eq!(runner.step().unwrap(), 0);
    assert_eq!(runner.particle_quads().len(), 7, "同帧两次爆发累加为 7 颗");
    let mut rate = None;
    runner.world().for_each::<ParticleEmitter>(|_, emitter| {
        rate = Some(emitter.rate);
    });
    assert_eq!(rate, Some(0.0), "脚本写入的速率在帧末命令结算后生效");

    assert_eq!(runner.step().unwrap(), 1);
    assert_eq!(runner.particle_quads().len(), 7, "爆发只消费一次");
}
