use std::rc::Rc;

use xgc_base::scene_catalog::{SceneCatalog, SceneFile};
use xgc_world::{AudioMixer, PhysicsBody, Transform, World};

use super::{mounts, step, Scripts};

const HUB: &str = "Scenes/Hub.ron";
const FINAL: &str = "Scenes/Final.ron";
const RAW_HUB: &str = r"  Scenes\Hub.ron  ";

fn catalog() -> Rc<SceneCatalog> {
    let catalog = SceneCatalog {
        entry_scene: HUB.into(),
        build_order: vec![FINAL.into(), RAW_HUB.into()],
        files: [(HUB, "scenes/hub.json"), (FINAL, "scenes/final.json")]
            .map(|(scene, world)| SceneFile {
                scene: scene.into(),
                world: world.into(),
            })
            .to_vec(),
    };
    catalog.validate().unwrap();
    Rc::new(catalog)
}

#[test]
fn scene_api_is_available_without_a_catalog() {
    let scripts = Scripts::new("scene_without_catalog");
    scripts.write(
        "scene.lua",
        r#"
        function start(ctx)
            assert(current_scene(ctx) == '')
            assert(scene_count(ctx) == 0)
            assert(scene_index(ctx) == nil)
            load_scene(ctx, [[ Scenes\Missing.ron ]])
            load_scene_at(ctx, 0)
            set_pos(ctx, 2, 0, 0)
        end
        "#,
    );
    let mut world = World::new();
    let actor = world.spawn((Transform::default(), mounts(&["scene.lua"])));
    let mut runtime = scripts.runtime();
    step(&mut runtime, &mut world);
    assert!(runtime.current_scene().is_none());
    assert!(runtime.take_scene_request().is_some());
    assert_eq!(runtime.take_scene_request(), None);
    assert_eq!(
        world.get::<Transform>(actor).unwrap().position,
        [2.0, 0.0, 0.0]
    );
}

#[test]
fn scene_order_uses_legacy_path_identity_and_requests_keep_raw_paths() {
    let scripts = Scripts::new("scene_order");
    scripts.write(
        "scene.lua",
        r#"
        function start(ctx)
            assert(scene_count(ctx) == 2)
            load_scene(ctx, 'unlisted.ron')
            if current_scene(ctx) == 'Scenes/Hub.ron' then
                assert(scene_index(ctx) == 1)
                load_scene_at(ctx, 0)
                load_scene(ctx, [[ ../unlisted.ron ]])
            else
                assert(current_scene(ctx) == [[ ./Scenes//Hub.ron ]])
                assert(scene_index(ctx) == nil)
                load_scene_at(ctx, 1)
            end
            load_scene_at(ctx, -1)
            load_scene_at(ctx, math.maxinteger)
        end
        "#,
    );
    let mut world = World::new();
    world.spawn((mounts(&["scene.lua"]),));
    let mut runtime = scripts.runtime();
    let catalog = catalog();
    let alias = " ./Scenes//Hub.ron ";
    assert_eq!(catalog.find_scene(alias).unwrap().unwrap().scene, HUB);
    runtime.set_scene_context(catalog, HUB.into());
    assert_eq!(runtime.current_scene().as_deref(), Some(HUB));
    step(&mut runtime, &mut world);
    assert_eq!(
        runtime.take_scene_request().as_deref(),
        Some(" ../unlisted.ron ")
    );
    assert_eq!(runtime.take_scene_request(), None);

    runtime.complete_scene_switch(&world, alias.into());
    assert_eq!(runtime.current_scene().as_deref(), Some(alias));
    step(&mut runtime, &mut world);
    assert_eq!(runtime.take_scene_request().as_deref(), Some(RAW_HUB));
    assert_eq!(runtime.take_scene_request(), None);
}

#[test]
fn scene_requests_roll_back_on_failed_mount_and_all_reload_preflights() {
    let scripts = Scripts::new("scene_request_rollback");
    scripts.write(
        "first.lua",
        "load_scene(nil, 'initial.ron'); function update(ctx) end",
    );
    scripts.write(
        "other.lua",
        "load_scene_at(nil, 0); load_scene(nil, 'discard.ron'); error('mount failed')",
    );
    let mut world = World::new();
    world.spawn((mounts(&["first.lua", "other.lua"]),));
    let mut runtime = scripts.runtime();
    runtime.set_scene_context(catalog(), HUB.into());
    runtime.run_frame(&mut world, 0.25);
    let error = runtime.take_error().unwrap();
    assert!(error.contains("other.lua") && error.contains("mount failed"));

    scripts.write(
        "first.lua",
        "load_scene(nil, 'rejected.ron'); error('reload failed')",
    );
    let error = runtime.reload_all().unwrap_err();
    assert!(error.contains("first.lua") && error.contains("reload failed"));
    scripts.write(
        "first.lua",
        "load_scene_at(nil, 1); function update(ctx) load_scene_at(ctx, 0) end",
    );
    runtime.reload_all().unwrap();
    assert_eq!(runtime.take_scene_request().as_deref(), Some("initial.ron"));
    assert_eq!(runtime.take_scene_request(), None);

    scripts.write("other.lua", "function update(ctx) end");
    step(&mut runtime, &mut world);
    assert_eq!(runtime.take_scene_request().as_deref(), Some(FINAL));
    assert_eq!(runtime.take_scene_request(), None);
}

#[test]
fn scene_unload_runs_in_order_with_old_snapshot_and_discards_old_work() {
    let scripts = Scripts::new("scene_unload");
    scripts.write(
        "actor.lua",
        r#"
        function start(ctx)
            if current_scene(ctx) == 'Scenes/Hub.ron' then
                state_set(ctx, 'old', true)
                set_bus_volume(ctx, 'bgm', 0.125)
                set_listener(ctx, 1, 2, 3, 0, 0, -1)
                play_sound(ctx, 'old.wav', 1, 1)
                load_scene_at(ctx, 0)
            else
                assert(current_scene(ctx) == 'Scenes/Final.ron' and scene_index(ctx) == 0)
                assert(state_get(ctx, 'old') == nil and pos(ctx).x == 30)
                assert(delta(ctx) == 0.25 and time(ctx) == 0.5)
                assert(action_down(ctx, 'Hold') and axis(ctx, 'Aim') == 0.25)
                assert(bus_volume(ctx, 'bgm') == 0.5)
                set_pos(ctx, 31, 0, 0)
            end
        end

        function on_destroy(ctx)
            assert(current_scene(ctx) == 'Scenes/Hub.ron' and scene_index(ctx) == 1)
            assert(state_get(ctx, 'old') and pos(ctx).x == 10)
            assert(delta(ctx) == 0 and time(ctx) == 0.25)
            assert(action_down(ctx, 'Hold') and axis(ctx, 'Aim') == 0.25)
            assert(bus_volume(ctx, 'bgm') == 0.125)
            set_pos(ctx, 99, 0, 0)
            set_velocity(ctx, self_id(ctx), 1, 2, 3)
            assert(ui_spawn_label(ctx, 'obsolete', 0, 0, 20) > 0)
            play_sound(ctx, 'unload.wav', 1, 1)
            set_bus_volume(ctx, 'bgm', 0.25)
            load_scene(ctx, 'discard.ron')
        end
        "#,
    );
    scripts.write(
        "second.lua",
        r#"
        function on_destroy(ctx)
            assert(pos(ctx).x == 99 and bus_volume(ctx, 'bgm') == 0.25)
            set_master_volume(ctx, 0.75)
            set_bus_volume(ctx, 'bgm', 0.375)
            error('continue unloading')
        end
        "#,
    );
    scripts.write(
        "other.lua",
        r#"
        function on_destroy(ctx)
            assert(bus_volume(ctx, 'bgm') == 0.375)
            set_bus_volume(ctx, 'bgm', 0.5)
        end
        "#,
    );

    let mut old = World::new();
    let first = old.spawn((
        Transform::default(),
        PhysicsBody::default(),
        mounts(&["actor.lua", "second.lua"]),
    ));
    old.spawn((mounts(&["other.lua"]),));
    let mut runtime = scripts.runtime();
    runtime.set_scene_context(catalog(), HUB.into());
    runtime.set_action("Hold", true);
    runtime.set_axis("Aim", 0.25);
    runtime.run_frame(&mut old, 0.25);
    assert_eq!(runtime.take_error(), None);
    assert_eq!(runtime.take_scene_request().as_deref(), Some(FINAL));
    old.get_mut::<Transform>(first).unwrap().position[0] = 10.0;
    let old_hash = old.state_hash();
    runtime.complete_scene_switch(&old, FINAL.into());
    assert_eq!(runtime.current_scene().as_deref(), Some(FINAL));
    assert_eq!(runtime.take_error(), None);
    assert_eq!(runtime.take_scene_request(), None);
    assert_eq!(runtime.entity_count(), 0);
    assert_eq!(runtime.script_count(), 0);
    assert_eq!(old.state_hash(), old_hash);
    runtime.finish_audio_frame(AudioMixer::default(), |mix, listener, commands| {
        assert_eq!(mix.master, 0.75);
        assert_eq!(mix.bgm, 0.5);
        assert!(listener.is_none());
        assert_eq!(commands.len(), 0);
    });

    let mut next = World::new();
    let actor = next.spawn((
        Transform {
            position: [30.0, 0.0, 0.0],
            ..Transform::default()
        },
        PhysicsBody::default(),
        mounts(&["actor.lua"]),
    ));
    assert_eq!(next.entity(actor), old.entity(first));
    runtime.run_frame(&mut next, 0.25);
    assert_eq!(runtime.take_error(), None);
    assert_eq!(runtime.take_scene_request(), None);
    assert_eq!(next.len(), 1);
    assert_eq!(next.drain_body_velocities().next(), None);
    assert_eq!(next.get::<Transform>(actor).unwrap().position[0], 31.0);
}
