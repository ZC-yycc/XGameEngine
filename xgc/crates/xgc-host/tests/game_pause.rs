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

#[test]
fn pause_mix_ducks_and_returns_sample_by_sample_with_live_ui_sfx() {
    let root = Files(std::env::temp_dir().join(format!("xgc_pause_mix_{}", std::process::id())));
    fs::create_dir_all(&root.0).unwrap();
    write_wav_mono(&root.0.join("amb.wav"), AUDIO_SAMPLE_RATE, &[0.4; 6400]).unwrap();
    write_wav_mono(&root.0.join("ui.wav"), AUDIO_SAMPLE_RATE, &[0.25, 0.125]).unwrap();
    fs::write(
        root.0.join("mix.lua"),
        r#"
        local n=0
        function start(ctx)
            set_pause_mix(ctx,0.25,1/30)
            play_sound_bus(ctx,"amb.wav","bgm",1,1)
            set_bus_volume(ctx,"sfx",0.5)
            set_master_volume(ctx,0.5)
        end
        function update(ctx)
            if n==0 then set_game_paused(ctx,true) end
        end
        function paused_update(ctx)
            n=n+1
            if n==3 then play_ui_sound(ctx,"ui.wav",1,1) end
            if n==4 then set_game_paused(ctx,false) end
        end"#,
    )
    .unwrap();
    let mut world = World::new();
    world.spawn((Script {
        paths: vec!["mix.lua".into()],
    },));
    let (mut runner, _) = ScriptedRunner::with_assets(world, asset_paths(Some(&root.0), &[]));
    let base = xgc_sim::load_wav(&root.0.join("amb.wav")).unwrap().samples[0];
    let ui = xgc_sim::load_wav(&root.0.join("ui.wav")).unwrap().samples;
    runner.listen_to_buses(Some([true; 4]));
    let mut prev = 1.;
    for step in 0..8 {
        runner.step().unwrap();
        let m = runner.bus_monitor().unwrap();
        let mut max_jump = 0f32;
        for (i, &sample) in runner.audio_samples().iter().enumerate() {
            let phase = (step * 800 + i + 1) as f32;
            let gain = match step {
                0 => 1.,
                1 | 2 => 1. - (phase - 800.) * 0.75 / 1600.,
                3 | 4 => 0.25,
                5 | 6 => 0.25 + (phase - 4000.) * 0.75 / 1600.,
                _ => 1.,
            };
            let key = if step == 3 && i < ui.len() {
                ui[i] * 0.5
            } else {
                0.
            };
            assert!(
                (sample - (base * gain + key) * 0.5).abs() < 1e-6,
                "{step} {i} {sample}"
            );
            assert_eq!(m.channels[0][i], key);
            assert!((m.channels[1][i] - base * gain).abs() < 1e-6);
            max_jump = max_jump.max((prev - gain).abs());
            prev = gain;
        }
        assert!(max_jump < 0.00047);
        eprintln!(
            "step {} first {:.8} last {:.8}",
            step + 1,
            m.output[0],
            m.output[799]
        );
        assert_eq!(m.output, runner.audio_samples());
    }
}

#[test]
fn pause_mix_reverses_partway_and_scene_reset_clears_mode_and_voices() {
    use xgc_sim::{AudioClip, SoftwareMixer};
    use xgc_world::PlaySound;
    let mut m = SoftwareMixer::new(8);
    let clip = std::sync::Arc::new(AudioClip {
        name: "clip".into(),
        sample_rate: 8,
        channels: 1,
        samples: vec![0.5; 64],
    });
    let sound = PlaySound::new("clip");
    m.play(clip.clone(), sound.clone());
    m.set_pause_mix(0., 1.);
    m.set_game_paused(true);
    assert_eq!(m.mix(2), [0.4375, 0.375]);
    // 每帧重复设置不能使过渡从头开始。半途反转，从上次末样本开始。
    m.set_pause_mix(0., 1.);
    m.set_game_paused(true);
    assert_eq!(m.mix(2), [0.3125, 0.25]);
    m.set_game_paused(false);
    assert_eq!(m.mix(2), [0.28125, 0.3125]);
    m.play_ui(clip.clone(), sound.clone());
    m.reset_scene();
    assert_eq!(m.voices(), 0);
    m.play(clip.clone(), sound.clone());
    m.set_game_paused(true);
    m.play_ui(clip, sound);
    assert_eq!(m.mix(5), [0.5; 5]);
    assert_eq!(m.voice_frame(0), Some(0));
    assert_eq!(m.voice_frame(1), Some(5));
    m.stop_clip("clip");
    assert_eq!(m.mix(1), [0.]);
}

#[test]
fn pause_mix_bad_fade_must_not_play_failed_ui_command_on_retry() {
    let root = Files(std::env::temp_dir().join(format!("xgc_bad_fade_{}", std::process::id())));
    fs::create_dir_all(&root.0).unwrap();
    write_wav_mono(&root.0.join("ui.wav"), AUDIO_SAMPLE_RATE, &[0.25; 1600]).unwrap();
    fs::write(
        root.0.join("ui.lua"),
        r#"
        local bad=true
        function update(ctx)
            if bad then
                bad=false
                play_ui_sound(ctx,"ui.wav",1,1)
                set_pause_mix(ctx,0.5,-1)
            end
        end"#,
    )
    .unwrap();
    let mut world = World::new();
    world.spawn((Script {
        paths: vec!["ui.lua".into()],
    },));
    let (mut r, _) = ScriptedRunner::with_assets(world, asset_paths(Some(&root.0), &[]));
    assert!(r.step().unwrap_err().contains("nonnegative"));
    assert!(r.audio_samples().iter().all(|s| *s == 0.));
    r.step().unwrap();
    assert!(
        r.audio_samples().iter().all(|s| *s == 0.),
        "恢复后播放了失败帧的点击声"
    );
}
