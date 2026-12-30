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

#[test]
fn distance_preview_measures_real_source_and_resets_without_moving_listener() {
    let (_tmp, mut ui) = fixture();
    let original = ui.app.state.world().world_data();
    click(&mut ui, "Open Mixer");
    click(&mut ui, "Distance Preview");
    let screen = ui.frame(vec![]);
    text(&screen, "Scene distance    1.00");
    text(&screen, "Output    0.175");
    click(&mut ui, "At Source");
    text(&ui.frame(vec![]), "Output    0.350");
    click(&mut ui, "Use Scene");
    text(&ui.frame(vec![]), "Output    0.175");
    click(&mut ui, "Back to Buses");
    text(&ui.frame(vec![]), "No samples");
    assert_eq!(ui.app.state.world().world_data(), original);
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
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

#[test]
fn distance_preview_script_listener_and_non_spatial_bus_are_separate() {
    let (tmp, mut ui) = fixture();
    fs::write(
        tmp.0.join("Scripts/fx.lua"),
        r#"function start(ctx) set_listener(ctx,0,4,0,0,0,-1) end"#,
    )
    .unwrap();
    click(&mut ui, "Open Mixer");
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.select(Some(ID));
    ui.app.state.pause();
    ui.frame(vec![]);
    ui.app.state.step().unwrap();
    text(&ui.frame(vec![]), "Distance    3.00");
    let runner = &ui.app.state.play.as_ref().unwrap().runner;
    let m = runner.bus_monitor().unwrap();
    let src = super::source(&ui.app.state);
    let clip = std::sync::Arc::new(xgc_sim::load_wav(&tmp.0.join(NEW)).unwrap());
    let mut exact = xgc_sim::SpatialAudition::new(src, m.mix, 3.).mixer(48_000, clip.clone());
    assert_eq!(exact.mix(800), runner.audio_samples());
    let mut flat = src.clone();
    flat.spatial = false;
    flat.bus = "master".into();
    let mix = xgc_world::AudioMixer {
        sfx: 0.,
        master: 0.5,
        ..Default::default()
    };
    let params = xgc_sim::SpatialAudition::new(&flat, mix, 60.);
    assert_eq!(params.gain_at(0.), params.gain_at(60.));
    assert_eq!(params.gain_at(0.), 0.175);
    assert_eq!(
        params.mixer(48000, clip.clone()).mix(1)[0],
        clip.samples[0] * 0.175
    );
    ui.app.state.stop();
}

#[test]
#[ignore = "默认音频设备，仅临时工程低电平脉冲"]
fn distance_preview_real_device_stops_on_hidden_selection_and_play() {
    let (tmp, mut ui) = workspace(NEW);
    let file = tmp.0.join(NEW);
    let valid = fs::read(&file).unwrap();
    click(&mut ui, "Open Mixer");
    click(&mut ui, "Distance Preview");
    fs::write(&file, "corrupt").unwrap();
    click(&mut ui, "Listen");
    text(
        &ui.frame(vec![]),
        "Cannot read WAV. Check Resources/Click.wav and try again.",
    );
    fs::write(&file, valid).unwrap();
    click(&mut ui, "Listen");
    std::thread::sleep(Duration::from_millis(150));
    text(&ui.frame(vec![]), "Stop Listening");
    click(&mut ui, "At Source");
    text(&ui.frame(vec![]), "Stop Listening");
    click(&mut ui, "Hide");
    for label in ["Window", "Audio Mixer", "Distance Preview", "Listen"] {
        click(&mut ui, label);
    }
    ui.app.state.select(None);
    ui.frame(vec![]);
    ui.app.state.select(Some(ID));
    click(&mut ui, "Distance Preview");
    text(&ui.frame(vec![]), "Listen");
    click(&mut ui, "Listen");
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    ui.frame(vec![]);
    text(&ui.frame(vec![]), "Play monitor");
    ui.app.state.stop();
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
#[ignore = "GPU 和 XGC_WINDOWS_OUTPUT，实际曲线交互"]
fn distance_preview_mouse_and_recovery_at_three_sizes() {
    use super::super::gpu::{frames_at, pointer, press};
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (tmp, ui) = fixture();
        let mut app = ui.app;
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{w}.png"));
        let original = app.state.world().world_data();
        press(w, &mut frame, &mut app, "Open Mixer", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Distance Preview",
            Some(&shot("buses")),
        );
        let view = frame(&mut app, vec![], Some(&shot("distance"))).0;
        text(&view, "Output    0.175");
        let points = view
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                egui::Shape::Path(p) if p.points.len() == 201 => Some(&p.points),
                _ => None,
            })
            .expect("衰减曲线");
        let first = points[0];
        let dest = first.lerp(points[200], 0.3);
        for events in [
            vec![egui::Event::PointerMoved(first)],
            vec![pointer(first, true)],
            vec![egui::Event::PointerMoved(dest)],
            vec![pointer(dest, false), egui::Event::PointerMoved(first)],
        ] {
            frame(&mut app, events, None);
        }
        let view = frame(&mut app, vec![], Some(&shot("drag"))).0;
        assert!(
            super::visible_text(&view, "Output    0.087").is_some()
                || super::visible_text(&view, "Output    0.088").is_some()
        );
        press(w, &mut frame, &mut app, "Use Scene", None);
        text(&frame(&mut app, vec![], None).0, "Output    0.175");
        fs::write(tmp.0.join(NEW), "invalid").unwrap();
        press(w, &mut frame, &mut app, "Listen", None);
        let view = frame(&mut app, vec![], Some(&shot("invalid"))).0;
        text(
            &view,
            "Cannot read WAV. Check Resources/Click.wav and try again.",
        );
        press(w, &mut frame, &mut app, "Dock Right", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Maximize",
            Some(&shot("distance-side")),
        );
        press(
            w,
            &mut frame,
            &mut app,
            "Back to Buses",
            Some(&shot("distance-max")),
        );
        assert_eq!(app.state.world().world_data(), original);
        assert!(!app.state.can_undo() && !app.state.is_dirty());
    }
}
