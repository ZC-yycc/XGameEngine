//! 从游戏脚本发起通关镜头，检查提前跳过与正常播完共享结算。
use std::{fs, path::PathBuf};
use xgc_host::{asset_paths, ScriptedRunner};
use xgc_world::{
    Camera, Command, ComponentData, ComponentId, GlobalTransform, ParticleEmitter, Script,
    Transform, Value, World,
};

struct Files(PathBuf);
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(stop: i32) {
    let dir =
        Files(std::env::temp_dir().join(format!("xgc-cutscene-{stop}-{}", std::process::id())));
    fs::create_dir_all(&dir.0).unwrap();
    let script = r#"
local controls, paid, ends = 0, 0, 0
function start(ctx)
    play_cutscene(ctx, self_id(ctx))
end
function update(ctx)
    local s=cutscene_status(ctx)
    for _,name in ipairs(s.events) do
        if name=="finish" then
            paid=paid+1
            save_set(ctx,"reward",paid)
            save_game(ctx,"route")
        end
    end
    if s.finished then ends=ends+1 end
    if s.playing then
        if s.frame==STOP then skip_cutscene(ctx) end
        return
    end
    if ends>0 then
        controls=controls+1
        set_pos(ctx,controls,save_get(ctx,"reward"),ends)
    end
end"#;
    fs::write(
        dir.0.join("route.lua"),
        script.replace("STOP", &stop.to_string()),
    )
    .unwrap();
    let mut world = World::new();
    let home = world.spawn((Camera::default(), GlobalTransform::default()));
    let a = world.spawn((
        Camera {
            active: false,
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let b = world.spawn((
        Camera {
            active: false,
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let spark = world.spawn((
        GlobalTransform::default(),
        ParticleEmitter {
            emitting: false,
            ..Default::default()
        },
    ));
    let actor = world.spawn((
        Transform::default(),
        GlobalTransform::default(),
        Script {
            paths: vec!["route.lua".into()],
        },
    ));
    let id = |k| world.entity(k).unwrap().raw();
    let tracks = format!(
        r#"(length:6,cameras:[(frame:0,camera:{}),(frame:2,camera:{})],bursts:[(frame:1,emitter:{},count:7)],events:[(frame:3,name:"finish",on_skip:true)])"#,
        id(a),
        id(b),
        id(spark)
    );
    let expected = [id(home), id(a), id(b)];
    let owner = world.entity(actor).unwrap();
    let registry = world.registry();
    let schema = registry
        .by_name("animation.cutscene")
        .expect("missing scene cutscene component");
    let plan = world.plan(vec![Command::AddComponent {
        entity: owner,
        component: ComponentData {
            component: ComponentId(schema.id),
            fields: vec![("tracks".into(), Value::String(tracks))],
        },
    }]);
    world.apply(&plan).unwrap();
    let (mut runner, _) = ScriptedRunner::with_assets(world, asset_paths(Some(&dir.0), &[]));
    let data = xgc_store::UserData::at(
        &dir.0,
        xgc_store::DataScope::Preview,
        &"ab1234567890abcdeffedcba09876543".parse().unwrap(),
    );
    runner.set_user_data(data.clone());
    let mut saves = 0;
    let end = if stop < 0 { 6 } else { stop + 1 };
    for i in 0..end + 4 {
        runner.step().unwrap();
        if let Some(ok) = runner.last_save_succeeded() {
            assert!(ok);
            saves += 1;
        }
        let camera = runner.world().active_camera().unwrap().0.raw();
        let pose = runner
            .world()
            .get::<Transform>(runner.world().key(owner).unwrap())
            .unwrap()
            .position;
        let n = runner.particle_quads().len();
        eprintln!("skip={stop} step={i} camera={camera} particles={n} pose={pose:?}");
        assert_eq!(
            camera,
            expected[if i >= end {
                0
            } else if i >= 2 {
                2
            } else {
                1
            }]
        );
        assert_eq!(n, if i >= 1 && end > 1 { 7 } else { 0 });
        assert_eq!(
            pose,
            if i <= end {
                [0.; 3]
            } else {
                [(i - end) as f32, 1., 1.]
            }
        );
    }
    assert_eq!(saves, 1);
    assert!(xgc_store::save_exists(&data.root().unwrap(), "route"));
}

#[test]
fn cutscene_reward_once_and_control_restored() {
    for stop in [-1, 0, 2, 3, 5] {
        run(stop);
    }
}
#[test]
fn cutscene_paused_update_cannot_steal_or_duplicate_an_event() {
    let dir = Files(std::env::temp_dir().join(format!("xgc-pause-shot-{}", std::process::id())));
    fs::create_dir_all(&dir.0).unwrap();
    fs::write(
        dir.0.join("pause.lua"),
        r#"
local seen=0
function start(ctx)
    play_cutscene(ctx,self_id(ctx))
    set_game_paused(ctx,true)
end
function paused_update(ctx)
    set_game_paused(ctx,false)
    if #cutscene_status(ctx).events~=0 then error("paused callback repeated an event") end
end
function update(ctx)
    for _,v in ipairs(cutscene_status(ctx).events) do
        if v=="cue" then seen=seen+1 end
    end
    set_pos(ctx,seen,0,0)
end"#,
    )
    .unwrap();
    let mut w = World::new();
    let camera = w.spawn((Camera::default(), GlobalTransform::default()));
    let tracks = format!(
        r#"(length:3,cameras:[(frame:0,camera:{})],bursts:[],events:[(frame:0,name:"cue",on_skip:true)])"#,
        w.entity(camera).unwrap().raw()
    );
    let k = w.spawn((
        Transform::default(),
        GlobalTransform::default(),
        xgc_world::Cutscene { tracks },
        Script {
            paths: vec!["pause.lua".into()],
        },
    ));
    let (mut runner, _) = ScriptedRunner::with_assets(w, asset_paths(Some(&dir.0), &[]));
    for _ in 0..6 {
        runner.step().unwrap();
    }
    assert_eq!(runner.world().get::<Transform>(k).unwrap().position[0], 1.);
}
#[test]
fn cutscene_lost_camera_restores_previous_camera_without_reward_and_can_restart() {
    use xgc_world::{Component, Cutscene};
    let dir = Files(std::env::temp_dir().join(format!("xgc-lost-shot-{}", std::process::id())));
    fs::create_dir_all(&dir.0).unwrap();
    fs::write(
        dir.0.join("recover.lua"),
        r#"
local paid = 0
function update(ctx)
    local s=cutscene_status(ctx)
    if #s.events>0 then paid=paid+1 end
    if not s.playing and not s.finished and paid==0 then
        play_cutscene(ctx,self_id(ctx))
    end
    set_pos(ctx,paid,0,0)
end"#,
    )
    .unwrap();
    let mut w = World::new();
    let home = w.spawn((Camera::default(), GlobalTransform::default()));
    let view = w.spawn((
        Camera {
            active: false,
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let home = w.entity(home).unwrap();
    let other = w.entity(view).unwrap();
    let tracks = format!(
        r#"(length:3,cameras:[(frame:0,camera:{})],bursts:[],events:[(frame:2,name:"reward",on_skip:true)])"#,
        other.raw()
    );
    let k = w.spawn((
        Transform::default(),
        GlobalTransform::default(),
        Cutscene { tracks },
        Script {
            paths: vec!["recover.lua".into()],
        },
    ));
    let (mut runner, _) = ScriptedRunner::with_assets(w, asset_paths(Some(&dir.0), &[]));
    runner.step().unwrap();
    assert_eq!(runner.world().active_camera().unwrap().0, other);
    runner
        .apply_commands(vec![Command::RemoveComponent {
            entity: other,
            component: Camera::ID,
        }])
        .unwrap();
    let error = runner.step().unwrap_err();
    assert!(error.contains("Check camera"), "{error}");
    assert_eq!(runner.world().active_camera().unwrap().0, home);
    assert_eq!(runner.world().get::<Transform>(k).unwrap().position[0], 0.);
    runner
        .apply_commands(vec![Command::AddComponent {
            entity: other,
            component: ComponentData::from_component(&Camera {
                active: false,
                ..Default::default()
            }),
        }])
        .unwrap();
    runner.step().unwrap();
    assert_eq!(runner.world().active_camera().unwrap().0, other);
    for _ in 0..5 {
        runner.step().unwrap();
    }
    assert_eq!(runner.world().get::<Transform>(k).unwrap().position[0], 1.);
    assert_eq!(runner.world().active_camera().unwrap().0, home);
}
