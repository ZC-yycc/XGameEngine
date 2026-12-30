//! 通过真实的 Fox 层栈、参数和状态转换检查图窗口。
use super::{
    animation::fox_project, click, text, visible_text, EditorState, EntityId, HierarchyUi,
};
const FOX_ID: EntityId = EntityId::from_raw(25);

#[test]
fn animator_graph_tracks_layers_and_selection_without_writes() {
    let project = fox_project();
    let mut state = EditorState::open(&project.0).unwrap();
    state.select(Some(FOX_ID));
    let before = state.world().world_data();
    let mut ui = HierarchyUi::with_state(state, 1280);
    for label in ["Window", "Animator", "Parameters"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "speed");
    click(&mut ui, "Layers");
    click(&mut ui, "upper");
    let upper = ui.frame(vec![]);
    text(&upper, "Natural");
    text(&upper, "b_Spine01_02");
    click(&mut ui, "Parameters");
    text(&ui.frame(vec![]), "survey");
    ui.app.state.select(None);
    let empty = ui.frame(vec![]);
    text(&empty, "Select an object with an Animator.");
    assert!(visible_text(&empty, "Natural").is_none());
    ui.app.state.select(Some(FOX_ID));
    text(&ui.frame(vec![]), "Idle");
    assert_eq!(before, ui.app.state.world().world_data());
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
#[ignore = "真实 GPU 与 XGC_WINDOWS_OUTPUT"]
fn animator_graph_drag_focus_and_pause_at_three_sizes() {
    use super::{egui, EditorApp};
    use crate::app::hierarchy_tests::gpu::{frames_at, pointer, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let project = fox_project();
        let mut state = EditorState::open(&project.0).unwrap();
        state.select(Some(FOX_ID));
        let initial = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |label: &str| out.join(format!("{label}-{w}.png"));
        press(w, &mut frame, &mut app, "Window", None);
        press(w, &mut frame, &mut app, "Animator", Some(&shot("menu")));
        frame(&mut app, vec![], None);
        let (base, _) = frame(&mut app, vec![], Some(&shot("base")));
        let idle = text(&base, "Idle");
        let walk = text(&base, "Walk");
        let moved = idle + egui::vec2(18., 22.);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(idle), pointer(idle, true)],
            None,
        );
        frame(&mut app, vec![egui::Event::PointerMoved(moved)], None);
        frame(&mut app, vec![pointer(moved, false)], None);
        let (after, _) = frame(&mut app, vec![], Some(&shot("drag")));
        assert!(text(&after, "Idle").distance(moved) < 2.);
        assert!(text(&after, "Walk").distance(walk) < 2.);
        let background = idle + egui::vec2(-104., -8.);
        let drag = background + egui::vec2(-20., 12.);
        frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(background),
                pointer(background, true),
            ],
            None,
        );
        frame(&mut app, vec![egui::Event::PointerMoved(drag)], None);
        frame(&mut app, vec![pointer(drag, false)], None);
        let (panned, _) = frame(&mut app, vec![], Some(&shot("pan")));
        assert!(text(&panned, "Walk").distance(walk + (drag - background)) < 2.);
        press(w, &mut frame, &mut app, "Zoom In", None);
        let (zoom, _) = frame(&mut app, vec![], None);
        assert!(text(&zoom, "Idle").distance(moved) > 10.);
        press(w, &mut frame, &mut app, "Frame All", None);
        let (reset, _) = frame(&mut app, vec![], None);
        assert!(text(&reset, "Idle").distance(idle) < 2.);
        let first = text(&reset, "#1");
        assert!(first.x > idle.x && first.x < walk.x);
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(first), pointer(first, pressed)],
                None,
            );
        }
        let (selected, _) = frame(&mut app, vec![], Some(&shot("edge")));
        text(&selected, "speed >= 0.5");
        text(&selected, "Condition unmet");
        press(w, &mut frame, &mut app, "Parameters", None);
        assert_eq!(initial, app.state.world().world_data());
        app.state.play(Default::default()).unwrap();
        app.state.pause();
        for _ in 0..151 {
            app.state.step().unwrap();
        }
        let paused = app.state.world().state_hash();
        frame(&mut app, vec![], None);
        let (live, _) = frame(&mut app, vec![], Some(&shot("live")));
        text(&live, "Current   Walk");
        text(&live, "Survey 93% → Walk 7%");
        text(&live, "Condition met");
        for label in ["Layers", "upper", "Dock Right"] {
            press(w, &mut frame, &mut app, label, None);
        }
        press(w, &mut frame, &mut app, "Parameters", Some(&shot("upper")));
        let (layer, _) = frame(&mut app, vec![], Some(&shot("parameter")));
        text(&layer, "survey");
        text(&layer, "Weight   60%");
        let spacing = text(&layer, "#1").distance(text(&layer, "#2"));
        let lines = layer.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "Walk 95% → Survey 5%" => {
                Some(t.galley.rows.len())
            }
            _ => None,
        });
        assert!(
            spacing >= 30. && lines == Some(1),
            "{w} 转场标签间距 {spacing} 混合权重行数 {lines:?}"
        );
        assert_eq!(app.state.world().state_hash(), paused);
        press(w, &mut frame, &mut app, "Stop", None);
        assert_eq!(app.state.world().world_data(), initial);
        press(w, &mut frame, &mut app, "Close", None);
        press(w, &mut frame, &mut app, "Window", None);
        press(w, &mut frame, &mut app, "Animator", None);
        text(&frame(&mut app, vec![], None).0, "Base Layer");
    }
}
