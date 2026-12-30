//! 只通过真实窗口和 Game 工具栏打开。没有渲染后端时不允许伪造空帧统计。
use super::{
    gpu::{frames_at, press},
    play_diagnostics::editor,
    text,
    unsaved::click,
    visible_text, EditorApp, EditorState,
};
use std::{path::PathBuf, time::Instant};

#[test]
fn stats_no_render_explains_missing_frame_and_redocking() {
    let (_tmp, mut ui) = editor("function update(ctx) end");
    let before = ui.app.state.world().world_data();
    for label in ["Window", "Stats"] {
        click(&mut ui, label);
    }
    let out = ui.frame(vec![]);
    text(&out, "Waiting for a rendered view");
    assert!(visible_text(&out, "0 FPS").is_none());
    assert!(ui.app.prompt.is_none());
    click(&mut ui, "Dock Right");
    ui.frame(vec![]);
    text(&ui.frame(vec![]), "Dock Bottom");
    click(&mut ui, "Maximize");
    ui.frame(vec![]);
    click(&mut ui, "Restore");
    ui.frame(vec![]);
    click(&mut ui, "Close");
    assert!(visible_text(&ui.frame(vec![]), "Waiting for a rendered view").is_none());
    click(&mut ui, "Window");
    click(&mut ui, "Stats");
    text(&ui.frame(vec![]), "Waiting for a rendered view");
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.is_dirty());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 同级 Dawnline 及 XGC_WINDOWS_OUTPUT"]
fn stats_two_cameras_freeze_pause_and_profile_at_three_widths() {
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let mut app = EditorApp::new(
            EditorState::load(&root.parent().unwrap().join("Dawnline"), false).unwrap(),
            Default::default(),
        );
        let before = app.state.world().world_data();
        for label in ["Window", "Game", "Stats"] {
            press(width, &mut frame, &mut app, label, None);
        }
        for _ in 0..3 {
            frame(&mut app, vec![], None);
        }
        let (view, _) = frame(&mut app, vec![], Some(&shot("game")));
        text(&view, "Game camera");
        text(&view, "UI draws");
        text(&view, "Scene camera");
        press(width, &mut frame, &mut app, "Freeze", None);
        let (id, game, scene) = app.stats.snapshot().unwrap();
        let game = game.unwrap();
        let scene = scene.unwrap();
        assert!(game.stats.draw_calls > 0 && game.stats.ui_draws > 0);
        assert!(scene.stats.draw_calls > 0 && scene.stats.ui_draws == 0);
        assert_eq!(game.size, app.game.size);
        assert_eq!(scene.size, app.viewport.as_ref().unwrap().size);
        press(width, &mut frame, &mut app, "Scene camera", None);
        let (view, _) = frame(&mut app, vec![], Some(&shot("scene")));
        text(&view, "Live");
        press(width, &mut frame, &mut app, "Inspect Frame", None);
        frame(&mut app, vec![], None);
        let (view, _) = frame(&mut app, vec![], Some(&shot("profiler")));
        text(&view, "Selected frame");
        text(&view, "CPU submit (ms)");
        assert_eq!(app.stats.snapshot().unwrap().0, id);
        press(width, &mut frame, &mut app, "Previous", None);
        assert!(app.stats.snapshot().unwrap().0 < id);
        press(width, &mut frame, &mut app, "Next", None);
        assert_eq!(app.stats.snapshot().unwrap().0, id);
        press(width, &mut frame, &mut app, "Clear", None);
        assert!(app.stats.snapshot().is_none());
        for label in ["Record", "Pause Capture", "Back to Stats"] {
            press(width, &mut frame, &mut app, label, None);
        }
        assert!(app.stats.snapshot().unwrap().0 > id);
        for label in ["Live", "Play", "Pause", "Step"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (view, _) = frame(&mut app, vec![], Some(&shot("paused")));
        text(&view, "Paused at step 1");
        assert_eq!(app.state.play_log.step, 1);
        let paused = app.stats.snapshot().unwrap().0;
        for _ in 0..3 {
            frame(&mut app, vec![], None);
            assert_eq!(app.stats.snapshot().unwrap().0, paused);
        }
        press(width, &mut frame, &mut app, "Step", None);
        frame(&mut app, vec![], None);
        assert_eq!(app.state.play_log.step, 2);
        assert!(app.stats.snapshot().unwrap().0 > paused);
        press(width, &mut frame, &mut app, "Stop", None);
        let (view, _) = frame(&mut app, vec![], None);
        text(&view, "Edit mode");
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}

#[test]
#[ignore = "需真实 GPU 和 Dawnline，在独立证据目录保存捕获"]
fn profile_archive_review_preserves_live_and_recovers_from_damage() {
    use super::gpu::frames_with_gpu;
    use super::GpuContext;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let project = root.parent().unwrap().join("Dawnline");
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let dir = out.join(format!("captures-{width}-{}", std::process::id()));
        let now = Instant::now();
        let mut frame = frames_with_gpu(
            width,
            height,
            || now,
            GpuContext::headless_with_timestamps().unwrap(),
        );
        let mut app = EditorApp::new(
            EditorState::load(&project, false).unwrap(),
            Default::default(),
        );
        app.stats.test_capture_directory(&dir);
        let before = app.state.world().world_data();
        let selected = app.state.selected();
        for label in [
            "Window",
            "Game",
            "Window",
            "Profiler",
            "Play",
            "Pause",
            "Step",
            "Step",
            "Capture GPU",
        ] {
            press(width, &mut frame, &mut app, label, None);
        }
        let id = app.stats.snapshot().unwrap().0;
        let (passes, span, _) = app.stats.device_data().unwrap();
        let count = passes.len();
        assert!(count > 1);
        press(width, &mut frame, &mut app, "Zoom In", None);
        let range = app.stats.visible_ids();
        for label in ["Captures", "Save Capture"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (screen, _) = frame(&mut app, vec![], Some(&shot("saved")));
        text(&screen, "Capture saved");
        let path = std::fs::read_dir(&dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let original = std::fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&original).contains("GitHubClone"));
        for label in ["Back to Profiler", "Previous"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let live = app.stats.snapshot().unwrap().0;
        assert!(live < id);
        for label in ["Captures", "Open Capture"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("opened")));
        text(&screen, "Saved capture");
        text(&screen, &format!("Frame {id}"));
        assert_eq!(app.stats.archive_snapshot(), Some((range, id, count, span)));
        press(width, &mut frame, &mut app, "Previous", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("fixed")));
        text(&screen, "Fixed steps");
        assert!(visible_text(&screen, "Locate Script").is_none());
        assert_eq!(app.state.selected(), selected);
        press(width, &mut frame, &mut app, "Captures", None);
        std::fs::write(&path, &original[..original.len() - 2]).unwrap();
        press(width, &mut frame, &mut app, "Open Capture", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("damaged")));
        text(&screen, "Capture integrity check failed.");
        press(width, &mut frame, &mut app, "Back to Profiler", None);
        let (screen, _) = frame(&mut app, vec![], None);
        text(&screen, &format!("Frame {live}"));
        std::fs::write(&path, &original).unwrap();
        for label in ["Captures", "Open Capture", "Dock Right"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("right")));
        text(&screen, "Saved capture");
        text(&screen, &format!("Frame {id}"));
        for label in ["Close", "Window", "Profiler", "Back to Live"] {
            press(width, &mut frame, &mut app, label, None);
        }
        assert_eq!(app.stats.snapshot().unwrap().0, live);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(app.state.play_log.step, 2);
        press(width, &mut frame, &mut app, "Stop", None);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn profile_archive_open_without_camera() {
    let (_tmp, mut ui) = editor("function update(ctx) end");
    for label in ["Window", "Profiler", "Captures"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Open Capture");
    click(&mut ui, "Back to Profiler");
    assert!(ui.app.stats.snapshot().is_none());
    assert!(!ui.app.state.is_dirty());
}
#[test]
#[ignore = "需 XGC_SAVE_PROJECT 同级 Dawnline。固定输入，先预热，再逐块测量"]
fn profile_steps_cost_and_same_world() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let path = root.parent().unwrap().join("Dawnline");
    let mut baseline = None;
    for round in 0..12 {
        let mut state = EditorState::load(&path, false).unwrap();
        state.play(Default::default()).unwrap();
        let runner = &mut state.play.as_mut().unwrap().runner;
        for _ in 0..60 {
            runner.step().unwrap();
        }
        let enabled = matches!(round % 4, 1 | 2);
        runner.profile_steps(enabled);
        let mut times = vec![];
        for _ in 0..15 {
            let started = Instant::now();
            for _ in 0..20 {
                runner.step().unwrap();
            }
            times.push(started.elapsed().as_secs_f64() * 50000.);
        }
        times.sort_by(f64::total_cmp);
        let hash = runner.world().state_hash();
        eprintln!(
            "round={round} enabled={enabled} us_per_step_median={:.3} p93={:.3} state={hash:016x}",
            times[7], times[13]
        );
        assert_eq!(*baseline.get_or_insert(hash), hash);
        let profile = runner.take_profile();
        assert_eq!(profile.is_some(), enabled);
        if let Some(p) = profile {
            assert_eq!(p.count, 300);
            assert!(p.total >= p.scripts.unwrap() + p.systems.physics.unwrap());
            assert!(!p.slowest.unwrap().path.is_empty());
            assert_eq!(runner.take_profile().unwrap().count, 0);
        }
    }
}

#[test]
#[ignore = "需 GPU 和 Dawnline。可控时钟检查单步、三步追帧、冻结定位和零步"]
fn profile_steps_record_stage_times_and_last_frame() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let now = std::cell::Cell::new(Instant::now());
        let mut frame = frames_at(width, height, || now.get());
        let mut app = EditorApp::new(
            EditorState::load(&root.parent().unwrap().join("Dawnline"), false).unwrap(),
            Default::default(),
        );
        let before = app.state.world().world_data();
        let selection = app.state.selected();
        for label in ["Window", "Profiler", "Play", "Pause", "Step"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("steps")));
        assert_eq!(app.state.play_log.step, 1);
        for name in ["Fixed steps", "Scripts", "Physics", "Animation"] {
            text(&screen, name);
        }
        let p = app.stats.fixed().unwrap();
        assert_eq!(p.count, 1);
        let hook = p.slowest.as_ref().unwrap();
        let target = hook.entity.unwrap();
        if hook.path == "guid://f79745604a17543da26e476e1c01f29d" {
            text(&screen, "Courier.lua");
        }
        eprintln!(
            "{width} step1 {:?} {:?} total={:?} scripts={:?}",
            p.systems, hook, p.total, p.scripts
        );
        let id = app.stats.snapshot().unwrap().0;
        press(width, &mut frame, &mut app, "Locate Script", None);
        assert_eq!(app.state.selected(), Some(target));
        press(width, &mut frame, &mut app, "Step", None);
        assert_eq!(app.state.play_log.step, 2);
        assert_eq!(app.stats.snapshot().unwrap().0, id);
        press(width, &mut frame, &mut app, "Record", None);
        press(width, &mut frame, &mut app, "Resume", None);
        now.set(now.get() + std::time::Duration::from_millis(51));
        frame(&mut app, vec![], None);
        assert_eq!(app.state.play_log.step, 5);
        assert_eq!(app.stats.fixed().unwrap().count, 3);
        let burst = app.stats.snapshot().unwrap().0;
        frame(&mut app, vec![], None);
        assert!(app.stats.fixed().is_none());
        press(width, &mut frame, &mut app, "Peak Steps", None);
        let (held, _) = frame(&mut app, vec![], Some(&shot("peak")));
        text(&held, "Frozen");
        let peak = app.stats.snapshot().unwrap().0;
        assert!(peak == id || peak == burst);
        if peak == burst {
            assert_eq!(app.stats.fixed().unwrap().count, 3);
            press(width, &mut frame, &mut app, "Previous", None);
            press(width, &mut frame, &mut app, "Next", None);
            assert_eq!(app.stats.snapshot().unwrap().0, peak);
        }
        press(width, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("steps-right")));
        press(width, &mut frame, &mut app, "Maximize", None);
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("steps-max")));
        press(width, &mut frame, &mut app, "Restore", None);
        press(width, &mut frame, &mut app, "Stop", None);
        assert!(app.stats.fixed().is_none());
        assert_eq!(app.state.world().world_data(), before);
        assert_eq!(app.state.selected(), selection);
        assert!(!app.state.is_dirty());
    }
}
#[test]
fn profile_steps_disabled_no_leftovers_and_paused_ui_no_physics() {
    let (_tmp, mut ui) = editor(
        "function update(ctx) set_game_paused(ctx,true) end\nfunction paused_update(ctx) end",
    );
    let state = &mut ui.app.state;
    state.play(Default::default()).unwrap();
    let runner = &mut state.play.as_mut().unwrap().runner;
    assert!(runner.take_profile().is_none());
    runner.profile_steps(true);
    runner.step().unwrap();
    let first = runner.take_profile().unwrap();
    assert!(first.systems.physics.is_some());
    assert!(first.slowest.is_some());
    runner.step().unwrap();
    let second = runner.take_profile().unwrap();
    assert_eq!(second.count, 1);
    assert!(second.systems.physics.is_none() && second.systems.animation.is_none());
    assert!(second.systems.interface.is_some() && second.particles.is_none());
    runner.step().unwrap();
    runner.profile_steps(false);
    assert!(runner.take_profile().is_none());
    runner.profile_steps(true);
    let empty = runner.take_profile().unwrap();
    assert_eq!(empty.count, 0);
    assert!(empty.systems.interface.is_none() && empty.slowest.is_none());
}

#[test]
#[ignore = "需真实 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn profile_range_frames_and_modules() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let mut app = EditorApp::new(
            EditorState::load(&root.parent().unwrap().join("Dawnline"), false).unwrap(),
            Default::default(),
        );
        let before = app.state.world().world_data();
        for label in ["Window", "Game", "Window", "Profiler", "Play", "Pause"] {
            press(width, &mut frame, &mut app, label, None);
        }
        for _ in 0..10 {
            press(width, &mut frame, &mut app, "Step", None);
        }
        press(width, &mut frame, &mut app, "Pause Capture", None);
        let end = app.stats.snapshot().unwrap().0;
        press(width, &mut frame, &mut app, "Previous", None);
        let selected = app.stats.snapshot().unwrap().0;
        assert!(selected < end);
        let all = app.stats.visible_ids();
        for label in ["Zoom In", "Zoom In", "CPU submit (ms)", "Fixed steps (ms)"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (screen, _) = frame(&mut app, vec![], Some(&shot("zoom")));
        text(&screen, "Fixed steps (ms)");
        assert_eq!(app.stats.visible_ids().len(), all.len().div_ceil(4));
        assert_eq!(app.stats.snapshot().unwrap().0, selected);
        press(width, &mut frame, &mut app, "Next", None);
        assert_eq!(app.stats.snapshot().unwrap().0, end);
        for label in ["Fixed steps (ms)", "GPU span (ms)"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (screen, _) = frame(&mut app, vec![], Some(&shot("gaps")));
        text(&screen, "No samples in range");
        for label in ["Zoom Out", "All Frames", "GPU span (ms)", "Draw calls"] {
            press(width, &mut frame, &mut app, label, None);
        }
        assert_eq!(app.stats.visible_ids(), all);
        let screen = frame(&mut app, vec![], None).0;
        let y = text(&screen, "All Frames").y + 32.;
        let left = super::egui::pos2(width as f32 * 0.3, y);
        let right = super::egui::pos2(width as f32 * 0.7, y);
        let shifted = |pos, pressed| super::egui::Event::PointerButton {
            pos,
            pressed,
            button: super::egui::PointerButton::Primary,
            modifiers: super::egui::Modifiers::SHIFT,
        };
        frame(
            &mut app,
            vec![
                super::egui::Event::PointerMoved(right),
                shifted(right, true),
            ],
            None,
        );
        frame(&mut app, vec![super::egui::Event::PointerMoved(left)], None);
        let calls = app.stats.snapshot().unwrap().1.unwrap().stats.draw_calls;
        let (drag, _) = frame(&mut app, vec![], Some(&shot("range")));
        assert!(
            visible_text(&drag, &format!("Peak {calls}   #{end}")).is_none(),
            "框选时不能把框外的全局峰值标成框内数据"
        );
        text(&drag, "Release to zoom");
        frame(
            &mut app,
            vec![
                shifted(left, false),
                super::egui::Event::PointerMoved(right),
            ],
            None,
        );
        frame(&mut app, vec![], None);
        let part = app.stats.visible_ids();
        assert!(part.len() > 1 && part.len() < all.len() / 2 + 2, "{part:?}");
        assert_eq!(part.first().copied(), Some(app.stats.snapshot().unwrap().0));
        for button in ["Previous", "Peak Steps", "Peak Submit"] {
            press(width, &mut frame, &mut app, button, None);
            assert!(part.contains(&app.stats.snapshot().unwrap().0));
        }
        press(width, &mut frame, &mut app, "All Frames", None);
        assert_eq!(app.stats.visible_ids(), all);
        press(width, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("calls")));
        text(&screen, "Draw calls");
        assert_eq!(app.state.play_log.step, 10);
        press(width, &mut frame, &mut app, "Record", None);
        for enabled in [false, true] {
            press(width, &mut frame, &mut app, "Modules", None);
            press(width, &mut frame, &mut app, "Fixed steps and scripts", None);
            let screen = frame(
                &mut app,
                vec![],
                Some(&shot(if enabled { "enabled" } else { "disabled" })),
            )
            .0;
            if visible_text(&screen, "Fixed steps and scripts").is_some() {
                press(width, &mut frame, &mut app, "Modules", None);
            }
            press(width, &mut frame, &mut app, "Step", None);
            frame(&mut app, vec![], None);
            assert_eq!(app.stats.fixed().is_some(), enabled);
        }
        assert_eq!(app.state.play_log.step, 12);
        press(width, &mut frame, &mut app, "Stop", None);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}
