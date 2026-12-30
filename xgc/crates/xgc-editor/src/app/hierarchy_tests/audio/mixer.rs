use super::{click, egui, text, workspace, EditorState, HierarchyUi, Scratch, ID, NEW};
use std::{
    fs,
    time::{Duration, Instant},
};

fn fixture() -> (Scratch, HierarchyUi<'static>) {
    let (tmp, ui) = workspace(NEW);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../projects/XGame/Resources/Materials");
    for file in ["BlueGloss.mat", "BlueGloss.mat.meta"] {
        fs::copy(dir.join(file), tmp.0.join("Resources").join(file)).unwrap();
    }
    // 只用脉冲，不依赖设备。BGM 是脚本发声，SFX 是带距离衰减的自动声源。
    let samples: Vec<_> = (0..16000)
        .map(|i| if i % 4 == 0 { 0.5 } else { -0.25 })
        .collect();
    xgc_sim::write_wav_mono(&tmp.0.join(NEW), 48000, &samples).unwrap();
    fs::write(
        tmp.0.join("Scripts/fx.lua"),
        r#"
        function start(ctx)
            set_master_volume(ctx, 0.8)
            set_bus_volume(ctx, "bgm", 0.5)
            play_sound_bus(ctx, "Resources/Click.wav", "bgm", 0.5, 1)
        end
    "#,
    )
    .unwrap();
    (tmp, ui)
}

fn tick(state: &mut EditorState) -> Vec<f32> {
    let mut block = vec![];
    state
        .advance_play_with_io(Duration::from_secs_f32(1. / 60.), None, |pcm, switched| {
            assert!(!switched);
            block.extend_from_slice(pcm);
        })
        .unwrap();
    assert_eq!(block.len(), 800);
    block
}

#[test]
fn bus_monitor_solo_mute_and_hidden_restore_preserve_reference_blocks() {
    let (tmp, mut ui) = fixture();
    let mut normal = EditorState::open(&tmp.0).unwrap();
    normal.play(Default::default()).unwrap();
    click(&mut ui, "Open Mixer");
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.select(Some(ID));
    ui.frame(vec![]);
    for (command, mask) in [
        ("", [true; 4]),
        ("Solo", [true, false, false, false]),
        ("Mute", [false, true, true, true]),
        ("Reset Monitor", [true; 4]),
        ("Solo", [true, false, false, false]),
        ("Hide", [true; 4]),
        ("Audio Mixer", [true; 4]),
        ("Solo", [true, false, false, false]),
        ("Close", [true; 4]),
    ] {
        if !command.is_empty() {
            if command == "Audio Mixer" {
                click(&mut ui, "Window");
            }
            click(&mut ui, command);
        }
        let expected = tick(&mut normal);
        let heard = tick(&mut ui.app.state);
        let runner = &ui.app.state.play.as_ref().unwrap().runner;
        assert_eq!(runner.audio_samples(), expected.as_slice());
        assert_eq!(normal.world().state_hash(), runner.world().state_hash());
        assert!(expected[0] > 0.16);
        eprintln!("{command:?} game {} listen {}", expected[0], heard[0]);
        if matches!(command, "Hide" | "Close") {
            assert!(runner.bus_monitor().is_none());
            assert_eq!(heard, expected);
            continue;
        }
        let m = runner.bus_monitor().unwrap();
        assert_eq!(m.audible, mask, "{command}");
        assert!((m.channels[0][0] - 0.0875).abs() < 0.0001);
        assert!((m.channels[1][0] - 0.125).abs() < 0.0001);
        assert_eq!(m.emitters, [(ID, Some(xgc_world::AudioBus::Sfx))]);
        if mask == [true; 4] {
            assert_eq!(heard, expected);
        } else {
            let only = usize::from(!mask[0]);
            for (sample, channel) in heard.iter().zip(&m.channels[only]) {
                assert_eq!(*sample, *channel * 0.8);
            }
        }
    }
    ui.app.state.stop();
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
}

#[test]
fn bus_monitor_return_to_scene_resets_even_when_panel_stays_open() {
    let (_tmp, mut ui) = fixture();
    click(&mut ui, "Open Mixer");
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    click(&mut ui, "Solo");
    ui.app.state.step().unwrap();
    let r = &ui.app.state.play.as_ref().unwrap().runner;
    assert_ne!(r.audio_samples(), r.bus_monitor().unwrap().output);
    click(&mut ui, "Scene");
    ui.app.state.step().unwrap();
    let r = &ui.app.state.play.as_ref().unwrap().runner;
    assert_eq!(r.bus_monitor().unwrap().audible, [true; 4]);
    assert_eq!(r.audio_samples(), r.bus_monitor().unwrap().output);
}

#[test]
fn bus_monitor_switch_clears_old_voices_levels_and_solo() {
    let (tmp, mut ui) = fixture();
    fs::write(
        tmp.0.join("Scripts/fx.lua"),
        r#"
        local n=0
        function update(ctx)
            n=n+1
            if n==2 then load_scene(ctx,"empty.json") end
        end"#,
    )
    .unwrap();
    click(&mut ui, "Open Mixer");
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    click(&mut ui, "Solo");
    ui.app.state.step().unwrap();
    assert!(ui
        .app
        .state
        .play
        .as_ref()
        .unwrap()
        .runner
        .bus_monitor()
        .unwrap()
        .output
        .iter()
        .any(|s| *s != 0.));
    ui.app.state.step().unwrap();
    text(&ui.frame(vec![]), "No samples");
    assert!(ui
        .app
        .state
        .play
        .as_ref()
        .unwrap()
        .runner
        .bus_monitor()
        .is_none());
    ui.app.state.step().unwrap();
    let r = &ui.app.state.play.as_ref().unwrap().runner;
    let current = r.bus_monitor().unwrap();
    assert_eq!(current.audible, [true; 4]);
    assert!(current.emitters.is_empty());
    assert_eq!(current.output, vec![0.; 800]);
    assert_eq!(current.output, r.audio_samples());
    text(&ui.frame(vec![]), "Silent");
}

fn aligned(view: &egui::FullOutput) {
    let x = text(view, "Peak dBFS").x;
    for label in ["-21.2", "-15.4", "-23.1"] {
        let pos = text(view, label);
        assert!((pos.x - x).abs() < 2., "{label} at {} vs {x}", pos.x);
    }
}

#[test]
#[ignore = "GPU 和 XGC_WINDOWS_OUTPUT，录制三档监听与停靠"]
fn bus_monitor_mouse_and_steps_at_three_sizes() {
    use super::super::gpu::{frames_at, press};
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (_tmp, ui) = fixture();
        let mut app = ui.app;
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "Window", None);
        press(w, &mut frame, &mut app, "Audio Mixer", Some(&shot("menu")));
        let view = frame(&mut app, vec![], Some(&shot("idle"))).0;
        text(&view, "No samples");
        press(w, &mut frame, &mut app, "Close", None);
        press(w, &mut frame, &mut app, "Open Mixer", Some(&shot("source")));
        app.state.play(Default::default()).unwrap();
        app.state.select(Some(ID));
        app.state.pause();
        press(w, &mut frame, &mut app, "Step", None);
        let view = frame(&mut app, vec![], Some(&shot("step"))).0;
        text(&view, "Playing source");
        text(&view, "Step 1    800 samples");
        press(w, &mut frame, &mut app, "Solo", None);
        press(w, &mut frame, &mut app, "Step", None);
        let view = frame(&mut app, vec![], Some(&shot("solo"))).0;
        text(&view, "Step 2    800 samples");
        aligned(&view);
        let m = app
            .state
            .play
            .as_ref()
            .unwrap()
            .runner
            .bus_monitor()
            .unwrap();
        assert_eq!(m.audible, [true, false, false, false]);
        press(w, &mut frame, &mut app, "Dock Right", None);
        press(w, &mut frame, &mut app, "Maximize", Some(&shot("side")));
        press(w, &mut frame, &mut app, "Reset Monitor", Some(&shot("max")));
        press(w, &mut frame, &mut app, "Step", None);
        let runner = &app.state.play.as_ref().unwrap().runner;
        assert_eq!(runner.bus_monitor().unwrap().output, runner.audio_samples());
        press(w, &mut frame, &mut app, "Close", None);
        assert!(app
            .state
            .play
            .as_ref()
            .unwrap()
            .runner
            .bus_monitor()
            .is_none());
        app.state.stop();
        assert!(!app.state.can_undo() && !app.state.is_dirty());
    }
}
