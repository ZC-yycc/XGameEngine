//! 宿主存档帧末执行器的整合回归：脚本变量 / 变换往返、跨场景读档与动态刚体恢复。
//!
//! 这些用例只走公开入口（`ScriptedRunner::step` + `xgc_store::read_save`），
//! 验证存档先于读档、读档先切场景再套状态，且物理恢复必须用
//! 存档时的世界位姿而不是下一物理步被速度积分后的 ECS 位姿。

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_base::{scene_catalog::SceneCatalog, EntityId};
use xgc_host::{asset_paths, ScriptedRunner};
use xgc_world::{
    Command, ComponentData, GlobalTransform, Name, PhysicsBody, SaveValue, Script, Transform,
    Velocity, World,
};

struct Assets(PathBuf);

impl Assets {
    fn new(label: &str, script: &str) -> Self {
        let root = Self(std::env::temp_dir().join(format!(
            "xgc_host_save_{label}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        fs::create_dir_all(&root.0).unwrap();
        fs::write(root.0.join("save.lua"), script).unwrap();
        root
    }

    fn profile(&self) -> xgc_store::UserData {
        xgc_store::UserData::at(
            &self.0,
            xgc_store::DataScope::Preview,
            &"ab1234567890abcdeffedcba09876543".parse().unwrap(),
        )
    }

    fn runner(&self, world: World) -> ScriptedRunner {
        let mut runner = ScriptedRunner::with_assets(world, asset_paths(Some(&self.0), &[])).0;
        runner.set_user_data(self.profile());
        runner
    }
}

impl Drop for Assets {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn script_world() -> World {
    let mut world = World::new();
    world.spawn((
        Transform::default(),
        Script {
            paths: vec!["save.lua".into()],
        },
    ));
    world
}

#[test]
fn script_roundtrip_restores_transform_and_variables() {
    let root = Assets::new(
        "roundtrip",
        r#"
        local frame = 0
        function update(ctx)
            frame = frame + 1
            if frame == 1 then
                assert(has_save(ctx, "slot1") == false)
                set_pos(ctx, 1, 2, 3)
                assert(save_set(ctx, "chapter", 3) == true)
                assert(entity_save_set(ctx, self_id(ctx), "hp", 77) == true)
                assert(save_game(ctx, "slot1") == nil)
            elseif frame == 2 then
                local p = pos(ctx)
                assert(math.abs(p.x - 1) < 1e-5 and math.abs(p.y - 2) < 1e-5 and math.abs(p.z - 3) < 1e-5)
                set_pos(ctx, 9, 9, 9)
                assert(save_set(ctx, "chapter", 9) == true)
                assert(entity_save_set(ctx, self_id(ctx), "hp", 1) == true)
                assert(load_game(ctx, "slot1") == nil)
            else
                assert(has_save(ctx, "slot1") == true)
                local slots = save_slots(ctx)
                assert(#slots == 1 and slots[1] == "slot1")
                local p = pos(ctx)
                assert(math.abs(p.x - 1) < 1e-5 and math.abs(p.y - 2) < 1e-5 and math.abs(p.z - 3) < 1e-5)
                assert(math.abs(save_get(ctx, "chapter") - 3) < 1e-9)
                assert(math.abs(entity_save_get(ctx, self_id(ctx), "hp") - 77) < 1e-9)
            end
        end
        "#,
    );
    let mut runner = root.runner(script_world());
    for expected in 0..3 {
        assert_eq!(runner.step().unwrap(), expected);
    }
    let world = runner.world();
    let key = world.entity_keys().next().unwrap().1;
    let transform = world.get::<Transform>(key).unwrap();
    assert_eq!(transform.position, [1.0, 2.0, 3.0]);

    assert!(!root.0.join("Saves").exists());
    let save = xgc_store::read_save(&root.profile().root().unwrap(), "slot1").unwrap();
    assert_eq!(save.format_version, xgc_world::SAVE_FORMAT_VERSION);
    assert_eq!(save.scene, "");
    assert_eq!(save.vars.get("chapter"), Some(&SaveValue::Number(3.0)));
    let state = save.entity(EntityId::from_raw(0)).unwrap();
    assert_eq!(state.position, [1.0, 2.0, 3.0]);
    assert_eq!(state.vars.get("hp"), Some(&SaveValue::Number(77.0)));
}

#[test]
fn same_step_load_observes_the_just_saved_slot() {
    let root = Assets::new(
        "ordered",
        r#"
        local n=0
        function update(ctx)
            n=n+1
            if n < 3 then
                set_pos(ctx,n,2,3)
                assert(save_set(ctx,"version",n))
                save_game(ctx,"exit")
                if n==2 then load_game(ctx,"exit") end
            else
                assert(has_save(ctx,"exit"))
                assert(save_get(ctx,"version")==2)
                assert(pos(ctx).x==2)
            end
        end
    "#,
    );
    let mut r = root.runner(script_world());
    r.step().unwrap();
    assert_eq!(r.last_save_succeeded(), Some(true));
    r.submit_step().unwrap();
    assert!(!r.save_pending());
    assert_eq!(r.last_save_succeeded(), Some(true));
    assert_eq!(r.drain_save_errors().count(), 0);
    r.step().unwrap();
    let save = xgc_store::read_save(&root.profile().root().unwrap(), "exit").unwrap();
    assert_eq!(save.entities[0].position, [2., 2., 3.]);
}

#[test]
fn submitted_save_finishes_on_profile_change_and_drop() {
    let root = Assets::new(
        "switch",
        r#"
        function update(ctx)
            assert(save_set(ctx,"n",7))
            save_game(ctx,"park")
        end
    "#,
    );
    let other = Assets::new("second", "");
    let mut runner = root.runner(script_world());
    runner.submit_step().unwrap();
    assert!(runner.save_pending());
    assert_eq!(runner.last_save_succeeded(), None);
    runner.set_user_data(other.profile());
    assert!(!runner.save_pending());
    assert_eq!(runner.last_save_succeeded(), None);
    let check = |a: &Assets| {
        assert_eq!(
            xgc_store::read_save(&a.profile().root().unwrap(), "park")
                .unwrap()
                .vars["n"],
            SaveValue::Number(7.)
        );
    };
    check(&root);
    assert!(!other.profile().root().unwrap().exists());
    runner.submit_step().unwrap();
    drop(runner);
    check(&other);
}

#[test]
fn polling_does_not_publish_a_newer_live_transform() {
    let root = Assets::new(
        "poll",
        r#"
        function start(ctx)
            set_pos(ctx, 4, 3, 2)
            save_game(ctx, "poll")
        end
    "#,
    );
    let mut runner = root.runner(script_world());
    runner.submit_step().unwrap();
    assert!(runner.save_pending());
    runner.rebase(xgc_world::WorldCell { x: 1, z: -2 });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !runner.poll_save() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(!runner.save_pending());
    assert_eq!(runner.last_save_succeeded(), Some(true));
    assert!(runner.poll_save());
    let save = xgc_store::read_save(&root.profile().root().unwrap(), "poll").unwrap();
    assert_eq!(save.origin, xgc_world::WorldCell::ZERO);
    assert_eq!(save.entities[0].position, [4., 3., 2.]);
}

#[test]
fn checkpoint_recovers_the_same_neighbourhood_after_restart() {
    let root = Assets::new(
        "origin",
        r#"
        function update(ctx)
            if has_save(ctx,"cross") then
                assert(load_game(ctx,"cross")==nil)
            else
                set_pos(ctx,32,4,96)
                assert(save_set(ctx,"visit",13)==true)
                assert(save_game(ctx,"cross")==nil)
            end
        end
    "#,
    );
    let cell = xgc_world::WorldCell { x: 781, z: -782 };
    let mut first = root.runner(script_world());
    first.rebase(cell);
    first.step().unwrap();
    drop(first);
    let save = xgc_store::read_save(&root.profile().root().unwrap(), "cross").unwrap();
    assert_eq!(save.origin, cell);
    assert_eq!(save.vars.get("visit"), Some(&SaveValue::Number(13.)));
    let mut resumed = root.runner(script_world());
    resumed.step().unwrap();
    let world = resumed.world();
    assert_eq!(world.origin(), cell);
    let key = world.key(EntityId::from_raw(0)).unwrap();
    let p = world
        .world_point(world.get::<Transform>(key).unwrap().position)
        .unwrap();
    assert_eq!(
        p.relative_to(xgc_world::WorldCell::ZERO),
        [100_000., 4., -100_000.]
    );
}

#[test]
fn retry_writes_the_checkpoint_from_before_a_same_step_scene_change() {
    let root = Assets::new(
        "retry",
        r#"function update(ctx)
            set_pos(ctx, 7, 8, 9)
            save_set(ctx, "leg", 3)
            save_game(ctx, "ridge")
            load_scene(ctx, "Scenes/B.json")
        end"#,
    );
    let profile = root.profile().root().unwrap();
    fs::create_dir_all(&profile).unwrap();
    let blocked = profile.join("Saves");
    fs::write(&blocked, b"busy").unwrap();
    let mut runner = root.runner(script_world());
    let catalog =
        SceneCatalog::from_world_paths("Scenes/A.json", ["Scenes/A.json", "Scenes/B.json"]);
    runner.set_scene_source(catalog, "Scenes/A.json".into(), 100, |_| {
        Ok(World::new().world_data())
    });
    runner.step().unwrap();
    assert_eq!(runner.last_save_succeeded(), Some(false));
    assert_eq!(runner.drain_save_errors().count(), 1);
    assert_eq!(&*runner.current_scene().unwrap(), "Scenes/B.json");
    assert!(!runner.retry_failed_save());
    fs::remove_file(blocked).unwrap();
    assert!(runner.retry_failed_save());
    assert_eq!(runner.last_save_succeeded(), Some(true));
    assert!(!runner.retry_failed_save());
    let saved = xgc_store::read_save(&profile, "ridge").unwrap();
    assert_eq!(saved.scene, "Scenes/A.json");
    assert_eq!(saved.vars.get("leg"), Some(&SaveValue::Number(3.)));
    assert_eq!(saved.entities[0].position, [7., 8., 9.]);
    assert_eq!(runner.scene_generation(), 1);
    assert_eq!(&*runner.current_scene().unwrap(), "Scenes/B.json");
    runner.step().unwrap();
    assert_eq!(runner.last_save_succeeded(), None);
}

#[test]
fn changing_profile_or_continuing_drops_the_pending_write() {
    let root = Assets::new(
        "original",
        r#"function start(ctx) save_game(ctx, "level") end"#,
    );
    let other = Assets::new("other", "");
    let profile = root.profile().root().unwrap();
    fs::create_dir_all(&profile).unwrap();
    fs::write(profile.join("Saves"), b"busy").unwrap();
    for decision in 0..3 {
        let mut runner = root.runner(script_world());
        runner.step().unwrap();
        assert_eq!(runner.last_save_succeeded(), Some(false));
        match decision {
            0 => runner.discard_failed_save(),
            1 => runner.set_user_data(other.profile()),
            _ => {
                runner.step().unwrap();
            }
        }
        assert_eq!(runner.last_save_succeeded(), None);
        assert!(!runner.retry_failed_save());
        assert!(!other.profile().root().unwrap().exists());
        assert_eq!(fs::read(profile.join("Saves")).unwrap(), b"busy");
    }
}

#[test]
fn load_game_switches_scene_first_and_replaces_variables() {
    let root = Assets::new(
        "scene",
        r#"
        local frame = 0
        function update(ctx)
            frame = frame + 1
            if current_scene(ctx) == "Scenes/A.json" then
                if frame == 1 and save_get(ctx, "chapter") == nil then
                    assert(save_set(ctx, "chapter", 5) == true)
                    assert(entity_save_set(ctx, entity_id(ctx, "crate"), "tag", "A") == true)
                    assert(save_game(ctx, "a_save") == nil)
                elseif frame == 2 then
                    assert(has_save(ctx, "a_save") == true)
                    assert(load_scene(ctx, "Scenes/B.json") == nil)
                elseif frame == 1 then
                    assert(math.abs(save_get(ctx, "chapter") - 5) < 1e-9)
                    assert(entity_save_get(ctx, entity_id(ctx, "crate"), "tag") == "A")
                    assert(entity_save_get(ctx, 99, "b_only") == nil)
                    local p = entity_pos(ctx, entity_id(ctx, "crate"))
                    assert(math.abs(p.x - 4) < 1e-5 and math.abs(p.y - 5) < 1e-5 and math.abs(p.z - 6) < 1e-5)
                    assert(save_game(ctx, "after") == nil)
                end
            else
                assert(frame == 1)
                assert(math.abs(save_get(ctx, "chapter") - 5) < 1e-9)
                assert(entity_save_get(ctx, 1, "tag") == nil)
                assert(entity_save_set(ctx, 99, "b_only", true) == true)
                assert(save_set(ctx, "chapter", 123) == true)
                assert(load_game(ctx, "a_save") == nil)
            end
        end
        "#,
    );
    let mut world_a = script_world();
    world_a.spawn((
        Transform {
            position: [4.0, 5.0, 6.0],
            ..Transform::default()
        },
        Name {
            value: "crate".into(),
        },
    ));
    let data_a = world_a.world_data();
    let mut world_b = script_world();
    world_b.spawn((
        Transform::default(),
        Name {
            value: "other".into(),
        },
    ));
    let data_b = world_b.world_data();

    let mut runner = root.runner(world_a);
    let mut catalog =
        SceneCatalog::from_world_paths("Scenes/A.json", ["Scenes/A.json", "Scenes/B.json"]);
    catalog.build_order.push("Scenes/A.json".into());
    catalog.validate().unwrap();
    let data_a_clone = data_a.clone();
    let data_b_clone = data_b.clone();
    runner.set_scene_source(catalog, "Scenes/A.json".into(), 100, move |file| {
        if file.scene == "Scenes/A.json" {
            Ok(data_a_clone.clone())
        } else {
            assert_eq!(file.scene, "Scenes/B.json");
            Ok(data_b_clone.clone())
        }
    });

    // 第 1 帧：A 存档；第 2 帧：A 请求切到 B；第 3 帧：B 请求读档回到 A；第 4 帧：A 验证后另存。
    for expected in 0..4 {
        assert_eq!(runner.step().unwrap(), expected);
    }
    assert_eq!(&*runner.current_scene().unwrap(), "Scenes/A.json");
    assert_eq!(runner.scene_generation(), 2);
    assert_eq!(runner.script_count(), 1);

    let after = xgc_store::read_save(&root.profile().root().unwrap(), "after").unwrap();
    assert_eq!(after.scene, "Scenes/A.json");
    assert_eq!(after.vars.get("chapter"), Some(&SaveValue::Number(5.0)));
    let crate_state = after.entity(EntityId::from_raw(1)).unwrap();
    assert_eq!(crate_state.position, [4.0, 5.0, 6.0]);
    assert_eq!(
        crate_state.vars.get("tag"),
        Some(&SaveValue::Text("A".into()))
    );
    assert!(!after.entities.iter().any(|entity| entity.id == 99));
    let key = runner
        .world()
        .entity_keys()
        .find(|(id, _)| id.raw() == 1)
        .unwrap()
        .1;
    let transform = runner.world().get::<Transform>(key).unwrap();
    assert_eq!(transform.position, [4.0, 5.0, 6.0]);
}

#[test]
fn load_restores_dynamic_body_pose_and_velocity_without_extra_integration() {
    let root = Assets::new(
        "physics",
        r#"
        local frame = 0
        function update(ctx)
            frame = frame + 1
            if frame == 1 then
                assert(save_game(ctx, "fall") == nil)
            elseif frame == 8 then
                assert(load_game(ctx, "fall") == nil)
            end
        end
        "#,
    );
    let mut world = World::new();
    let key = world.spawn((
        Transform {
            position: [0.0, 5.0, 0.0],
            ..Transform::default()
        },
        GlobalTransform {
            position: [0.0, 5.0, 0.0],
            ..GlobalTransform::default()
        },
        Velocity::default(),
        PhysicsBody {
            kind: "dynamic".into(),
            shape: "auto".into(),
            ..PhysicsBody::default()
        },
    ));
    let id = world.entity(key).unwrap();
    let plan = world.plan(vec![Command::AddComponent {
        entity: id,
        component: ComponentData::from_component(&Script {
            paths: vec!["save.lua".into()],
        }),
    }]);
    world.apply(&plan).unwrap();
    let mut runner = root.runner(world);
    for _ in 0..8 {
        runner.step().unwrap();
    }

    let save = xgc_store::read_save(&root.profile().root().unwrap(), "fall").unwrap();
    let saved = save.entity(id).unwrap().clone();
    let key = runner.world().key(id).unwrap();
    let restored = runner.world().get::<Transform>(key).unwrap();
    for axis in 0..3 {
        assert!(
            (restored.position[axis] - saved.position[axis]).abs() < 1e-5,
            "position axis {axis}: {:?} != {:?}",
            restored.position,
            saved.position
        );
    }
    let velocity = runner.world().get::<Velocity>(key).unwrap();
    for axis in 0..3 {
        assert!(
            (velocity.linear[axis] - saved.linear_velocity[axis]).abs() < 1e-5,
            "velocity axis {axis}: {:?} != {:?}",
            velocity.linear,
            saved.linear_velocity
        );
    }

    // 同机参考：从存档位姿 + 存档速度全新起跑一帧。若恢复错误地用了被
    // VelocitySystem 再积分一次的 ECS 位姿，这里会多出一拍速度位移。
    let mut reference_world = World::new();
    let ref_key = reference_world.spawn((
        Transform {
            position: saved.position,
            rotation: saved.rotation,
            scale: saved.scale,
        },
        GlobalTransform {
            position: saved.position,
            rotation: saved.rotation,
            scale: saved.scale,
        },
        Velocity {
            linear: saved.linear_velocity,
        },
        PhysicsBody {
            kind: "dynamic".into(),
            shape: "auto".into(),
            ..PhysicsBody::default()
        },
    ));
    let ref_id = reference_world.entity(ref_key).unwrap();
    reference_world.queue_body_velocity(ref_id, saved.linear_velocity);
    let mut reference =
        ScriptedRunner::with_assets(reference_world, asset_paths(Some(&root.0), &[])).0;

    runner.step().unwrap();
    reference.step().unwrap();

    let actual = runner.world().get::<Transform>(key).unwrap();
    let expected = reference.world().get::<Transform>(ref_key).unwrap();
    for axis in 0..3 {
        assert!(
            (actual.position[axis] - expected.position[axis]).abs() < 1e-4,
            "position axis {axis}: loaded {:?} != reference {:?}",
            actual.position,
            expected.position
        );
    }
    let actual_velocity = runner.world().get::<Velocity>(key).unwrap();
    let expected_velocity = reference.world().get::<Velocity>(ref_key).unwrap();
    for axis in 0..3 {
        assert!(
            (actual_velocity.linear[axis] - expected_velocity.linear[axis]).abs() < 1e-4,
            "velocity axis {axis}: loaded {:?} != reference {:?}",
            actual_velocity.linear,
            expected_velocity.linear
        );
    }
}
