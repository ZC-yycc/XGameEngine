//! 用真实选择器和 Fox 三段剪辑验证预览范围、独立时钟、换模型与撤销。
use super::{
    click, egui, model, model_project, text, visible_text, workspace, EditorApp, EditorState, FOX,
    SPINNER,
};
use crate::app::hierarchy_tests::gpu::{frames_at, pointer, press};
use std::{path::PathBuf, time::Instant};

#[test]
fn model_clips_list_clock_and_reset_without_editing() {
    let tmp = model_project();
    let mut ui = workspace(&tmp);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Built-in cube");
    click(&mut ui, "Fox.gltf");
    let out = ui.frame(vec![]);
    text(&out, "Mesh   25.19 × 79.03 × 154.72 m");
    text(&out, "#16   25.19 × 79.03 × 154.72 m");
    for name in ["Rest pose", "Survey", "Walk", "Run"] {
        text(&out, name);
    }
    click(&mut ui, "Walk");
    text(&ui.frame(vec![]), "0.00 / 0.71 s");
    click(&mut ui, "Play clip");
    let at = ui.ctx.input(|i| i.time);
    let frame = ui.input(egui::RawInput {
        time: Some(at + 0.20),
        ..Default::default()
    });
    text(&frame, "Pause clip");
    text(&frame, "0.20 / 0.71 s");
    click(&mut ui, "Hide");
    click(&mut ui, "Window");
    click(&mut ui, "Resource Picker");
    text(&ui.frame(vec![]), "Play clip");
    click(&mut ui, "Run");
    text(&ui.frame(vec![]), "0.00 / 1.16 s");
    click(&mut ui, "Box.glb");
    let out = ui.frame(vec![]);
    assert!(visible_text(&out, "Play clip").is_none() && visible_text(&out, "Walk").is_none());
    click(&mut ui, "Cancel");
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo() && !ui.app.state.is_playing());
}

#[test]
#[ignore = "需要 GPU，实际时间轴拖动和换模后拾取范围，仅临时工程"]
fn model_clips_scrub_and_pick_at_three_widths() {
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = model_project();
        let mut state = EditorState::open(&tmp.0).unwrap();
        state.select(Some(SPINNER));
        let mut app = EditorApp::new(state, Default::default());
        app.field_query = "render.mesh".into();
        let mut frame = frames_at(w, h, Instant::now);
        let path = |tag: &str| out.join(format!("{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "Built-in cube", None);
        press(w, &mut frame, &mut app, "Fox.gltf", None);
        press(w, &mut frame, &mut app, "Run", Some(&path("rest")));
        let first = frame(&mut app, vec![], Some(&path("start"))).0;
        let cursor = text(&first, "0.00 / 1.16 s");
        let start = cursor - egui::vec2(240., 0.);
        let end = cursor - egui::vec2(100., 0.);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
            None,
        );
        frame(&mut app, vec![egui::Event::PointerMoved(end)], None);
        frame(&mut app, vec![pointer(end, false)], None);
        let scrubbed = frame(&mut app, vec![], Some(&path("scrub"))).0;
        assert!(
            visible_text(&scrubbed, "0.00 / 1.16 s").is_none(),
            "未能拖动时间轴"
        );
        assert!(!app.state.can_undo() && !app.state.is_playing());
        press(w, &mut frame, &mut app, "Dock Right", None);
        press(w, &mut frame, &mut app, "Rest pose", Some(&path("side")));
        press(w, &mut frame, &mut app, "Apply Model", None);
        assert_eq!(model(&app.state), FOX);
        let bounds = app
            .viewport
            .as_mut()
            .unwrap()
            .renderer
            .selection_bounds(app.state.world(), &[SPINNER])
            .unwrap()
            .unwrap();
        for (i, size) in [25.19, 79.03, 154.72].into_iter().enumerate() {
            assert!((bounds.max[i] - bounds.min[i] - size).abs() < 0.005);
        }
        assert!(app.state.undo().unwrap() && !app.state.can_undo());
        assert_eq!(model(&app.state), "builtin://cube");
    }
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，核对只读 XGame 中百分之一比例的狐狸"]
fn model_clips_xgame_scale_and_playback() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(super::EntityId::from_raw(25)));
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        app.field_query = "render.mesh".into();
        let mut frame = frames_at(w, h, Instant::now);
        let path = |tag: &str| out.join(format!("{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "Fox.gltf", None);
        let base = frame(&mut app, vec![], Some(&path("fox"))).0;
        text(&base, "Mesh   25.19 × 79.03 × 154.72 m");
        text(&base, "#25   0.25 × 0.79 × 1.55 m");
        for (clip, tag) in [("Walk", "walk"), ("Survey", "survey"), ("Run", "run")] {
            press(w, &mut frame, &mut app, clip, None);
            press(w, &mut frame, &mut app, "Play clip", None);
            for _ in 0..4 {
                frame(&mut app, vec![], None);
            }
            let moving = frame(&mut app, vec![], Some(&path(tag))).0;
            text(&moving, "Pause clip");
            assert!(visible_text(&moving, "#25   0.25 × 0.79 × 1.55 m").is_none());
            press(w, &mut frame, &mut app, "Pause clip", None);
            text(&frame(&mut app, vec![], None).0, "Play clip");
        }
        press(w, &mut frame, &mut app, "Cancel", None);
        assert!(!app.state.is_playing() && !app.state.is_dirty() && !app.state.can_undo());
        assert_eq!(app.state.world().world_data(), before);
    }
}
