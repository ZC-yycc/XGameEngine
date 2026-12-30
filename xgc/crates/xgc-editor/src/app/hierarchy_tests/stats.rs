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
