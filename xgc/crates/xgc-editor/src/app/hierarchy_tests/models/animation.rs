//! 剪辑预览只采样现有模型，不运行脚本，不改写导入数据或场景。
use super::{click, egui, fixture, text, visible_text, workspace, SPINNER};

#[test]
fn animation_sheet_preview_steps_and_recovers_after_selection_change() {
    let project = fixture();
    let mut ui = workspace(&project);
    for button in ["Built-in cube", "Fox.gltf", "Apply Model"] {
        click(&mut ui, button);
    }
    let scene = ui.app.state.world().world_data();
    for button in ["Window", "Animation", "Walk", "Next Frame"] {
        click(&mut ui, button);
    }
    text(&ui.frame(vec![]), "Frame 1");
    click(&mut ui, "Previous Frame");
    text(&ui.frame(vec![]), "Frame 0");
    click(&mut ui, "Play Clip");
    let start = ui.ctx.input(|i| i.time);
    let running = ui.input(egui::RawInput {
        time: Some(start + 0.2),
        ..Default::default()
    });
    text(&running, "Pause Clip");
    text(&running, "Frame 12");
    click(&mut ui, "Hide");
    click(&mut ui, "Window");
    click(&mut ui, "Animation");
    text(&ui.frame(vec![]), "Play Clip");
    ui.app.state.select(None);
    let empty = ui.frame(vec![]);
    text(&empty, "Select an object with an animated model.");
    assert!(visible_text(&empty, "Walk").is_none());
    ui.app.state.select(Some(SPINNER));
    text(&ui.frame(vec![]), "Walk");
    assert_eq!(scene, ui.app.state.world().world_data());
    assert!(!ui.app.state.is_playing());
    ui.app.state.undo().unwrap();
    assert_eq!(super::model(&ui.app.state), "builtin://cube");
    assert!(visible_text(&ui.frame(vec![]), "Walk").is_none());
}

#[test]
#[ignore = "真实 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn animation_sheet_fox_scrub_and_dock_at_three_sizes() {
    use super::{EditorApp, EditorState, EntityId};
    use crate::app::hierarchy_tests::gpu::{frames_at, pointer, press};
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(EntityId::from_raw(25)));
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |name: &str| out.join(format!("{name}-{w}.png"));
        press(w, &mut frame, &mut app, "Window", None);
        let (menu, _) = frame(&mut app, vec![], None);
        text(&menu, "Reset Layout");
        press(w, &mut frame, &mut app, "Animation", Some(&shot("menu")));
        press(w, &mut frame, &mut app, "Run", None);
        let (start, _) = frame(&mut app, vec![], Some(&shot("sheet")));
        let y = text(&start, "Filter tracks").y;
        let from = egui::pos2(w as f32 * 0.55, y);
        let to = egui::pos2(w as f32 * 0.84, y);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(from), pointer(from, true)],
            None,
        );
        frame(&mut app, vec![egui::Event::PointerMoved(to)], None);
        frame(&mut app, vec![pointer(to, false)], None);
        let (scrub, _) = frame(&mut app, vec![], Some(&shot("scrub")));
        assert!(visible_text(&scrub, "Frame 0").is_none());
        text(&scrub, "Play Clip");
        for label in ["Curves", "Maximize"] {
            press(w, &mut frame, &mut app, label, None);
        }
        press(w, &mut frame, &mut app, "Restore", Some(&shot("curve")));
        press(w, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (side, _) = frame(&mut app, vec![], None);
        let cursors: Vec<_>=side.shapes.iter().filter_map(|item|match &item.shape{
            egui::Shape::LineSegment{points,stroke} if matches!(stroke.color,egui::epaint::ColorMode::Solid(c) if c==crate::app::theme::GOLD) && points[0].x==points[1].x && points[0].x>w as f32*0.5=>Some(points[0].x),
            _=>None,
        }).collect();
        assert_eq!(cursors.len(), 2, "{w} 标尺和曲线都应显示游标 {cursors:?}");
        assert!(
            (cursors[0] - cursors[1]).abs() < 1.0,
            "{w} 时间刻度和曲线错位 {cursors:?}"
        );
        press(w, &mut frame, &mut app, "Dopesheet", Some(&shot("side")));
        press(w, &mut frame, &mut app, "Filter tracks", None);
        frame(
            &mut app,
            vec![egui::Event::Text("missing-track-123".into())],
            None,
        );
        let (filter, _) = frame(&mut app, vec![], Some(&shot("filtered")));
        text(&filter, "No matching tracks");
        press(w, &mut frame, &mut app, "Close", None);
        press(w, &mut frame, &mut app, "Window", None);
        press(w, &mut frame, &mut app, "Animation", None);
        text(&frame(&mut app, vec![], None).0, "Survey");
        assert_eq!(before, app.state.world().world_data());
        assert!(!app.state.is_dirty() && !app.state.can_undo() && !app.state.is_playing());
    }
}

#[test]
fn animation_sheet_shortcut_opens_without_changing_selection() {
    let project = fixture();
    let mut ui = workspace(&project);
    ui.frame(vec![]);
    ui.input(egui::RawInput {
        modifiers: egui::Modifiers::COMMAND,
        events: vec![egui::Event::Key {
            key: egui::Key::Num6,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
        ..Default::default()
    });
    text(&ui.frame(vec![]), "Animation");
    assert_eq!(ui.app.state.selected(), Some(SPINNER));
}

#[test]
fn animation_sheet_missing_buffer_clears_the_pose_and_reload_retries() {
    let project = fixture();
    let mut ui = workspace(&project);
    for label in [
        "Built-in cube",
        "Fox.gltf",
        "Apply Model",
        "Window",
        "Animation",
        "Walk",
        "Loop",
        "Play Clip",
    ] {
        click(&mut ui, label);
    }
    let now = ui.ctx.input(|i| i.time);
    let end = ui.input(egui::RawInput {
        time: Some(now + 1.),
        ..Default::default()
    });
    text(&end, "Play Clip");
    text(&end, "0.708 / 0.708 s");
    let buffer = project.0.join("Resources/Fox.bin");
    let data = std::fs::read(&buffer).unwrap();
    std::fs::write(&buffer, b"bad").unwrap();
    click(&mut ui, "Reload Model");
    let bad = ui.frame(vec![]);
    text(
        &bad,
        "Cannot read the model. Check its files and use Reload Model.",
    );
    assert!(visible_text(&bad, "Walk").is_none());
    std::fs::write(&buffer, data).unwrap();
    click(&mut ui, "Reload Model");
    text(&ui.frame(vec![]), "Walk");
    assert!(!ui.app.state.is_playing());
}
