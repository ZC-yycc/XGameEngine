//! 用同一段运动、粒子与波形对照脚本时钟与整场暂停，输入仍走宿主。
use std::fs;
use xgc_host::{asset_paths, ScriptedRunner, AUDIO_SAMPLE_RATE};
use xgc_sim::write_wav_mono;
use xgc_world::{
    GlobalTransform, HostUiInput, ParticleEmitter, Script, Transform, UiElement, UiInteraction,
    UiLayout, Velocity, World,
};

struct Files(std::path::PathBuf);
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn play(name: &str, source: &str, paused_steps: usize) {
    let root = Files(std::env::temp_dir().join(format!("xgc_pause_{name}_{}", std::process::id())));
    fs::create_dir_all(&root.0).unwrap();
    fs::write(root.0.join("menu.lua"), source).unwrap();
    let samples = (0..6400)
        .map(|i| if i < 800 { 0.25 } else { 0.5 })
        .collect::<Vec<_>>();
    write_wav_mono(&root.0.join("tone.wav"), AUDIO_SAMPLE_RATE, &samples).unwrap();
    let mut world = World::new();
    let actor = world.spawn((
        Transform::default(),
        GlobalTransform::default(),
        Velocity {
            linear: [6., 0., 0.],
        },
        ParticleEmitter {
            rate: 60.,
            max_particles: 16,
            lifetime: [10., 10.],
            emitting: true,
            ..Default::default()
        },
    ));
    let falling = world.spawn((
        Transform {
            position: [0., 10., 0.],
            ..Default::default()
        },
        xgc_world::PhysicsBody::default(),
        Velocity::default(),
    ));
    let button = world.spawn((
        UiElement {
            kind: "button".into(),
            offset_max: [140., 52.],
            ..Default::default()
        },
        UiLayout::default(),
        UiInteraction::default(),
        Script {
            paths: vec!["menu.lua".into()],
        },
    ));
    let (mut runner, _) = ScriptedRunner::with_assets(world, asset_paths(Some(&root.0), &[]));
    let x = |r: &ScriptedRunner| r.world().get::<Transform>(actor).unwrap().position[0];
    assert_eq!(runner.step().unwrap(), 0);
    let y = |r: &ScriptedRunner| r.world().get::<Transform>(falling).unwrap().position[1];
    let vy = |r: &ScriptedRunner| r.world().get::<Velocity>(falling).unwrap().linear[1];
    let fall = (y(&runner), vy(&runner));
    assert!(fall.0 < 10. && fall.1 < 0.);
    let first = x(&runner);
    assert!(first > 0.);
    let quads = runner.particle_quads().to_vec();
    assert!(!quads.is_empty());
    assert!(runner.audio_samples().iter().any(|s| *s > 0.2));
    for i in 0..paused_steps {
        let step = runner
            .step_with_ui_input(HostUiInput {
                navigation: Some("tab"),
                confirm: i + 1 == paused_steps,
                viewport: Some([720, 1280]),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(step, 1 + i as u64);
        assert_eq!(x(&runner), first);
        assert_eq!((y(&runner), vy(&runner)), fall);
        assert_eq!(runner.particle_quads(), quads);
        assert!(runner.audio_samples().iter().all(|s| *s == 0.));
        let ui = runner.world().get::<UiInteraction>(button).unwrap();
        assert!(ui.focused);
        assert_eq!(ui.clicked, i + 1 == paused_steps);
    }
    runner.step().unwrap();
    assert!((x(&runner) - 2. * first).abs() < 1e-6);
    assert!(y(&runner) < fall.0 && (vy(&runner) - 2. * fall.1).abs() < 1e-5);
    assert_ne!(runner.particle_quads(), quads);
    assert!(runner.audio_samples().iter().any(|s| *s > 0.4));
    assert!(!runner.world().get::<UiInteraction>(button).unwrap().clicked);
}

#[test]
fn game_pause_freezes_motion_audio_and_particles_but_accepts_menu_input() {
    play(
        "game",
        r#"
    local opened, fixed = nil, 0
    function start(ctx)
        play_sound(ctx,"tone.wav",1,1)
        set_time_scale(ctx,0.5)
    end
    function update(ctx)
        if not opened then
            opened=time(ctx)
            set_game_paused(ctx,true)
            assert(game_paused(ctx))
        else
            assert(not game_paused(ctx) and fixed==1)
            assert(time(ctx)>opened and time_scale(ctx)==0.5)
        end
    end
    function fixed_update(ctx) fixed=fixed+1 end
    function paused_update(ctx)
        assert(delta(ctx)==0 and time(ctx)==opened and fixed==1)
        assert(ui_focused(ctx,self_id(ctx)))
        if ui_clicked(ctx,self_id(ctx)) then set_game_paused(ctx,false) end
    end
    "#,
        8,
    );
}

#[test]
fn game_pause_script_clock_zero_alone_keeps_world_running() {
    play(
        "clock",
        r#"
    function start(ctx)
        set_time_scale(ctx,0)
        play_sound(ctx,"tone.wav",1,1)
    end
    function update(ctx)
        if time_scale(ctx)==0 then assert(time(ctx)>0) end
    end
    "#,
        0,
    );
}
