//! 多选事件按唯一的另一列寻址。即使值相同也要核对各自的来源。
use super::super::{click, egui, slots::components, text, visible_text, EditorState, HierarchyUi};
use super::{events, fixture, id, Animator};
use crate::scratch::Scratch;

const TIME: &str = "Event time (s)";

fn sample() -> (Scratch, HierarchyUi<'static>) {
    let a = events(&[("Land", 0.125), ("Jump", 0.25)]);
    let b = events(&[("Jump", 0.25), ("Land", 0.375)]);
    let first = events(&[("Jump", 0.25), ("Land", 0.75)]);
    let second = events(&[("Land", 0.625), ("Jump", 0.25)]);
    let (tmp, mut ui) = fixture([a, b], [first, second]);
    ui.app.state.select_many(vec![id(23), id(24)]);
    (tmp, ui)
}

fn search(ui: &mut HierarchyUi<'_>, query: &str) {
    click(ui, "Search common properties");
    ui.frame(vec![egui::Event::Text(query.into())]);
}

fn check(state: &EditorState, first: f32, second: f32) {
    let w = state.world();
    for (n, data) in [
        (23, [("Land", first), ("Jump", 0.25)]),
        (24, [("Jump", 0.25), ("Land", second)]),
    ] {
        assert_eq!(
            w.get::<Animator>(w.key(id(n)).unwrap()).unwrap(),
            &events(&data)
        );
    }
}

#[test]
fn prefab_event_bulk_time_copy_reset_revert_and_save() {
    let (tmp, mut ui) = sample();
    let before = ui.app.state.world().world_data();
    search(&mut ui, "events Land");
    click(&mut ui, TIME);
    click(&mut ui, "Use #24");
    check(&ui.app.state, 0.375, 0.375);
    click(&mut ui, "Reset Field");
    check(&ui.app.state, 0., 0.);
    click(&mut ui, "Compare Prefabs");
    text(&ui.frame(vec![]), "2 of 2 differ");
    click(&mut ui, "Revert Field");
    check(&ui.app.state, 0.75, 0.625);
    click(&mut ui, "Save");
    check(&EditorState::open(&tmp.0).unwrap(), 0.75, 0.625);
    for _ in 0..3 {
        click(&mut ui, "Undo");
    }
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
}

#[test]
fn prefab_event_bulk_names_by_time_no_neighbor_changes() {
    let a = events(&[("Jump", 0.25), ("Left", 0.125)]);
    let b = events(&[("Right", 0.125), ("Jump", 0.25)]);
    let first = events(&[("落地", 0.125), ("Jump", 0.25)]);
    let second = events(&[("Jump", 0.25), ("着地", 0.125)]);
    let (_tmp, mut ui) = fixture([a, b], [first, second]);
    ui.app.state.select_many(vec![id(23), id(24)]);
    let before = ui.app.state.world().world_data();
    search(&mut ui, "0.125 name");
    click(&mut ui, "Event name");
    click(&mut ui, "Use #23");
    let w = ui.app.state.world();
    assert_eq!(
        w.get::<Animator>(w.key(id(24)).unwrap()).unwrap().events,
        events(&[("Left", 0.125), ("Jump", 0.25)]).events
    );
    click(&mut ui, "Compare Prefabs");
    click(&mut ui, "Revert Field");
    let w = ui.app.state.world();
    for (n, data) in [
        (23, [("Jump", 0.25), ("落地", 0.125)]),
        (24, [("着地", 0.125), ("Jump", 0.25)]),
    ] {
        assert_eq!(
            w.get::<Animator>(w.key(id(n)).unwrap()).unwrap(),
            &events(&data)
        );
    }
    click(&mut ui, "Undo");
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn prefab_event_bulk_repeated_name_time_and_missing_allow_inspection_only() {
    let a = events(&[("Land", 0.125), ("Jump", 0.25)]);
    for (b, query, field) in [
        (events(&[("Land", 0.5), ("Land", 0.75)]), "land", TIME),
        (
            events(&[("Land", 0.25), ("Jump", 0.25)]),
            "name 0.25",
            "Event name",
        ),
        (events(&[("Other", 0.125)]), "land", TIME),
        (events(&[("Other", 0.1250001)]), "name 0.125", "Event name"),
    ] {
        let (_tmp, mut ui) = fixture([a.clone(), b], [a.clone(), a.clone()]);
        ui.app.state.select_many(vec![id(23), id(24)]);
        let before = ui.app.state.world().world_data();
        search(&mut ui, query);
        click(&mut ui, field);
        let view = ui.frame(vec![]);
        for action in ["Reset Field", "Use #23", "Compare Prefabs"] {
            assert!(visible_text(&view, action).is_none());
        }
        click(&mut ui, "Inspect #24");
        assert_eq!(ui.app.state.inspected(), Some(id(24)));
        assert_eq!(ui.app.field_query, "events");
        assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    }
}

#[test]
fn prefab_event_bulk_reject_source_reorder_and_retry() {
    let (tmp, mut ui) = sample();
    let before = ui.app.state.world().world_data();
    search(&mut ui, "land time");
    click(&mut ui, TIME);
    click(&mut ui, "Compare Prefabs");
    let a = events(&[("Land", 0.75), ("Jump", 0.25)]);
    let b = events(&[("Land", 0.625), ("Jump", 0.25)]);
    components(&tmp.0, [a, b]);
    click(&mut ui, "Revert Field");
    text(
        &ui.frame(vec![]),
        "Source or instance changed. Refresh and review again.",
    );
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    click(&mut ui, "Refresh Sources");
    click(&mut ui, "Revert Field");
    check(&ui.app.state, 0.75, 0.625);
}

#[test]
#[ignore = "隔离工程与 GPU，需 XGC_WINDOWS_OUTPUT"]
fn prefab_event_bulk_at_three_widths() {
    use super::super::super::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (tmp, mut ui) = sample();
        super::super::slots::copy_sample(&tmp.0, "Resources/Box.glb");
        let app = &mut ui.app;
        app.state = EditorState::open(&tmp.0).unwrap();
        app.state.select_many(vec![id(23), id(24)]);
        app.content_open = Some(false);
        let before = app.state.world().world_data();
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("bulk-{tag}-{w}.png"));
        press(w, &mut frame, app, "Search common properties", None);
        frame(app, vec![egui::Event::Text("events Land".into())], None);
        press(w, &mut frame, app, TIME, Some(&shot("match")));
        press(
            w,
            &mut frame,
            app,
            "Compare Prefabs",
            Some(&shot("choices")),
        );
        frame(app, vec![], None);
        let screen = frame(app, vec![], Some(&shot("review"))).0;
        text(&screen, "2 of 2 differ");
        assert!(text(&screen, "Revert Field").y < h as f32 - 30.);
        let a = events(&[("Jump", 0.25), ("Land", 0.75)]);
        let duplicate = events(&[("Land", 0.625), ("Land", 0.875)]);
        components(&tmp.0, [a.clone(), duplicate]);
        press(w, &mut frame, app, "Revert Field", None);
        let error = frame(app, vec![], Some(&shot("blocked"))).0;
        assert!(visible_text(&error, "Revert Field").is_none());
        assert!(app.state.world().world_data() == before && !app.state.can_undo());
        components(&tmp.0, [a, events(&[("Land", 0.625), ("Jump", 0.25)])]);
        press(w, &mut frame, app, "Refresh Sources", None);
        press(w, &mut frame, app, "Revert Field", None);
        frame(app, vec![], None);
        frame(app, vec![], Some(&shot("restored")));
        check(&app.state, 0.75, 0.625);
        press(w, &mut frame, app, "Undo", None);
        assert!(app.state.world().world_data() == before);
    }
}
