use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_base::{scene_catalog::SceneCatalog, EntityId};
use xgc_host::{asset_paths, ScriptedRunner, AUDIO_SAMPLE_RATE};
use xgc_sim::{load_wav, write_wav_mono};
use xgc_world::{
    AudioSource, Command, ComponentData, GlobalTransform, ParticleEmitter, Script, Transform, World,
};

struct Assets(PathBuf);

impl Drop for Assets {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn reloading_the_current_scene_starts_fresh_voices_particles_and_handles() {
    let root = Assets(std::env::temp_dir().join(format!(
        "xgc_scene_switch_{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    fs::create_dir_all(&root.0).unwrap();
    let wav = root.0.join("tone.wav");
    let mut input = vec![0.5; 800];
    input.extend([0.25; 800]);
    input.extend([0.75; 800]);
    write_wav_mono(&wav, AUDIO_SAMPLE_RATE, &input).unwrap();
    let samples = load_wav(&wav).unwrap().samples;
    fs::write(root.0.join("room.lua"), SOURCE).unwrap();

    let mut world = World::new();
    let old_key = world.spawn((
        Transform::default(),
        GlobalTransform::default(),
        ParticleEmitter {
            rate: 120.0,
            seed: 42,
            ..Default::default()
        },
        AudioSource {
            clip: "tone.wav".into(),
            looping: true,
            autoplay: true,
            spatial: false,
            ..Default::default()
        },
    ));
    let actor_id = world.entity(old_key).unwrap();
    let plan = world.plan(vec![Command::AddComponent {
        entity: actor_id,
        component: ComponentData::from_component(&Script {
            paths: vec!["room.lua".into()],
        }),
    }]);
    world.apply(&plan).unwrap();
    let scene_data = world.world_data();
    let (mut runner, _) = ScriptedRunner::with_assets(world, asset_paths(Some(&root.0), &[]));
    let mut catalog = SceneCatalog::from_world_paths("Scenes/room.json", ["Scenes/room.json"]);
    catalog.build_order.push("Scenes/room.json".into());
    catalog.validate().unwrap();
    runner.set_scene_source(catalog, "Scenes/room.json".into(), 100, move |file| {
        assert_eq!(file.scene, "Scenes/room.json");
        Ok(scene_data.clone())
    });

    assert_eq!(runner.step().unwrap(), 0);
    let first_particles = runner.particle_quads().to_vec();
    assert!(!first_particles.is_empty());
    assert_eq!(runner.audio_samples(), vec![samples[0] * 0.25; 800]);
    assert_eq!(runner.scene_generation(), 0);
    assert_eq!(runner.script_count(), 1);

    assert_eq!(runner.step().unwrap(), 1);
    assert_eq!(runner.scene_generation(), 1);
    assert_eq!(&*runner.current_scene().unwrap(), r"  Scenes\room.json  ");
    assert_eq!(runner.script_count(), 0);
    assert_eq!(runner.world().len(), 1);
    assert!(!runner.world().is_alive(old_key));
    assert!(runner.world().key(actor_id).is_some());
    assert_eq!(runner.world().next_entity_id().raw(), 101);
    assert!(runner.particle_quads().is_empty());
    assert_eq!(runner.audio_samples(), vec![0.0; 800]);

    assert_eq!(runner.step().unwrap(), 2);
    assert_eq!(runner.scene_generation(), 1);
    assert_eq!(runner.script_count(), 1);
    assert!(runner.world().key(EntityId::from_raw(100)).is_none());
    assert!(runner.world().key(EntityId::from_raw(101)).is_some());
    assert_eq!(runner.particle_quads(), first_particles);
    assert_eq!(runner.audio_samples(), vec![samples[0] * 0.25; 800]);
}

const SOURCE: &str = r#"
local step = 0
function start(ctx)
    assert(scene_index(ctx) == 0)
    if current_scene(ctx) == 'Scenes/room.json' then
        set_master_volume(ctx, 0.5)
        set_bus_volume(ctx, 'sfx', 0.5)
    else
        assert(bus_volume(ctx, 'sfx') == 0.5)
        assert(ui_spawn_label(ctx, 'new world', 0, 0, 12) == 101)
    end
end
function update(ctx)
    step = step + 1
    if step == 2 then
        load_scene(ctx, [[  Scenes\room.json  ]])
    end
end
function on_destroy(ctx)
    assert(current_scene(ctx) == 'Scenes/room.json' and delta(ctx) == 0)
    assert(ui_spawn_label(ctx, 'old world', 0, 0, 12) == 100)
    play_sound(ctx, 'tone.wav', 1, 1)
    load_scene_at(ctx, 0)
end
"#;

#[test]
fn failed_scene_load_keeps_previous_world_and_runtime_alive() {
    let root = Assets(std::env::temp_dir().join(format!(
        "xgc_scene_load_failure_{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    fs::create_dir_all(&root.0).unwrap();
    fs::write(
        root.0.join("room.lua"),
        r#"
local frame = 0
function update(ctx)
    frame = frame + 1
    if frame == 1 then
        load_scene(ctx, 'Scenes/missing.json')
    else
        assert(current_scene(ctx) == 'Scenes/room.json')
        assert(pos(ctx).x == 7)
    end
end
"#,
    )
    .unwrap();

    let mut world = World::new();
    let key = world.spawn((
        Transform {
            position: [7.0, 0.0, 0.0],
            ..Transform::default()
        },
        GlobalTransform::default(),
        Script {
            paths: vec!["room.lua".into()],
        },
    ));
    let id = world.entity(key).unwrap();
    let (mut runner, _) = ScriptedRunner::with_assets(world, asset_paths(Some(&root.0), &[]));
    let catalog = SceneCatalog::from_world_paths(
        "Scenes/room.json",
        ["Scenes/room.json", "Scenes/missing.json"],
    );
    catalog.validate().unwrap();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let observed = requests.clone();
    runner.set_scene_source(catalog, "Scenes/room.json".into(), 100, move |file| {
        observed.borrow_mut().push(file.scene.clone());
        Err(format!("测试装载失败：{}", file.scene))
    });

    assert_eq!(runner.step().unwrap(), 0);
    assert_eq!(&*requests.borrow(), &["Scenes/missing.json"]);
    assert_eq!(runner.scene_generation(), 0);
    assert_eq!(&*runner.current_scene().unwrap(), "Scenes/room.json");
    assert_eq!(runner.world().key(id), Some(key));
    assert_eq!(
        runner.world().get::<Transform>(key).unwrap().position,
        [7.0, 0.0, 0.0]
    );
    assert_eq!(runner.script_count(), 1);

    assert_eq!(runner.step().unwrap(), 1);
    assert_eq!(runner.scene_generation(), 0);
    assert_eq!(runner.world().key(id), Some(key));
    assert_eq!(runner.script_count(), 1);
}
