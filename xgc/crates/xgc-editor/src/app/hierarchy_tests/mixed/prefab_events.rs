//! 预制体事件表没有永久编号。顺序变化后只允许用唯一的另一列定位。
use super::{id, slots::fixture};
use xgc_world::{AnimEvent, Animator, Component};

mod group;

fn events(rows: &[(&str, f32)]) -> Animator {
    Animator {
        events: rows.iter().map(|&(n, t)| AnimEvent::new(n, t)).collect(),
        ..Default::default()
    }
}

#[test]
fn prefab_event_time_follows_name_after_reorder() {
    let mut local = events(&[("Land", 0.125), ("Jump", 0.25)]);
    let source = events(&[("Jump", 0.25), ("Land", 0.75)]);
    let (_tmp, mut ui) = fixture([local.clone(), local.clone()], [source.clone(), source]);
    let state = &mut ui.app.state;
    let before = state.world().world_data();
    state
        .revert_prefab_field(id(23), Animator::ID.0, "events[0].time")
        .unwrap();
    local.events[0].time = 0.75;
    let w = state.world();
    assert_eq!(
        w.get::<Animator>(w.key(id(23)).unwrap()).unwrap().events,
        local.events
    );
    assert!(state.undo().unwrap() && state.world().world_data() == before);
}

#[test]
fn prefab_event_name_follows_exact_time_after_reorder() {
    let mut local = events(&[("Spare", 0.125), ("Jump", 0.25)]);
    let source = events(&[("Jump", 0.25), ("Land", 0.125)]);
    let (_tmp, mut ui) = fixture([local.clone(), local.clone()], [source.clone(), source]);
    let state = &mut ui.app.state;
    state
        .revert_prefab_field(id(23), Animator::ID.0, "events[0].name")
        .unwrap();
    local.events[0].name = "Land".into();
    let w = state.world();
    assert_eq!(
        w.get::<Animator>(w.key(id(23)).unwrap()).unwrap().events,
        local.events
    );
}

#[test]
fn prefab_event_missing_or_duplicate_never_falls_back_to_index() {
    let local = events(&[("Land", 0.125), ("Jump", 0.25)]);
    let one = events(&[("Jump", 0.25), ("Land", 0.75)]);
    let (tmp, mut ui) = fixture([local.clone(), local.clone()], [one.clone(), one.clone()]);
    let state = &mut ui.app.state;
    let before = state.world().world_data();
    for (src, leaf) in [
        (events(&[("Land", 0.75), ("Land", 0.625)]), "time"),
        (events(&[("Jump", 0.25), ("Stop", 0.625)]), "time"),
        (events(&[("Jump", 0.25)]), "time"),
        (events(&[("Hit", 0.125), ("Start", 0.125)]), "name"),
        (events(&[("Start", 0.25), ("Jump", 0.1250001)]), "name"),
        (events(&[(" ", 0.125), ("Jump", 0.25)]), "name"),
    ] {
        super::slots::components(&tmp.0, [one.clone(), src.clone()]);
        let path = format!("events[0].{leaf}");
        assert!(
            state
                .prefab_field_plan(&[id(23), id(24)], Animator::ID.0, &path)
                .is_err(),
            "{:?}",
            src.events
        );
        assert!(state
            .revert_prefab_field(id(24), Animator::ID.0, &path)
            .is_err());
        assert!(state.world().world_data() == before && !state.can_undo());
    }
}

#[test]
fn prefab_event_source_changed_after_review_requires_a_fresh_click() {
    let local = events(&[("Land", 0.125)]);
    let a = events(&[("Land", 0.75)]);
    let b = events(&[("Jump", 0.75)]);
    let (tmp, mut ui) = fixture([local.clone(), local], [a.clone(), a.clone()]);
    ui.app.state.select(Some(id(23)));
    ui.app.field_query = "events".into();
    let initial = ui.app.state.world().world_data();
    super::click(&mut ui, "time (s)");
    super::slots::components(&tmp.0, [b, a]);
    super::click(&mut ui, "Revert Field");
    assert!(
        ui.app.state.world().world_data() == initial && !ui.app.state.can_undo(),
        "同一时刻改名后仍套用旧预览"
    );
}

#[test]
fn prefab_event_group_follows_each_local_index_and_rejects_duplicate_local_times() {
    let a = events(&[("落地", 0.125), ("Jump", 0.25)]);
    let b = events(&[("Jump", 0.25), ("落地", 0.375)]);
    let first = events(&[("Jump", 0.25), ("落地", 0.75)]);
    let second = events(&[("落地", 0.625), ("Jump", 0.25)]);
    let (_tmp, mut ui) = fixture([a.clone(), b], [first.clone(), second]);
    let state = &mut ui.app.state;
    let before = state.world().world_data();
    let review = state
        .prefab_field_plan(&[id(23), id(24)], Animator::ID.0, "events[0].time")
        .unwrap();
    assert_eq!(review.sources[1].field.local, "events[1].time");
    assert_eq!(review.sources[1].field.source, "events[0].time");
    state.apply_edit_plan(&review.plan).unwrap();
    let w = state.world();
    for (n, list) in [
        (23, [("落地", 0.75), ("Jump", 0.25)]),
        (24, [("Jump", 0.25), ("落地", 0.625)]),
    ] {
        assert_eq!(
            w.get::<Animator>(w.key(id(n)).unwrap()).unwrap().events,
            events(&list).events
        );
    }
    assert!(state.undo().unwrap() && state.world().world_data() == before);
    let bad = events(&[("Run", 0.25), ("Jump", 0.25)]);
    let (_dir, mut other) = fixture([bad, a], [first.clone(), first]);
    assert!(other
        .app
        .state
        .revert_prefab_field(id(23), Animator::ID.0, "events[0].name")
        .is_err());
    assert!(!other.app.state.can_undo());
}

#[test]
#[ignore = "独立柱体副本，需 GPU 和 XGC_WINDOWS_OUTPUT"]
fn prefab_event_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        text, visible_text,
    };
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let local = events(&[("Land", 0.125), ("Jump", 0.25)]);
        let source = events(&[("Jump", 0.25), ("Land", 0.75)]);
        let (tmp, mut ui) = fixture([local.clone(), local], [source.clone(), source.clone()]);
        super::slots::copy_sample(&tmp.0, "Resources/Box.glb");
        let app = &mut ui.app;
        app.state = super::EditorState::open(&tmp.0).unwrap();
        app.state.select(Some(id(23)));
        app.content_open = Some(false);
        let before = app.state.world().world_data();
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("event-{tag}-{w}.png"));
        app.field_query = "events".into();
        press(w, &mut frame, app, "time (s)", Some(&shot("list")));
        frame(app, vec![], None);
        let screen = frame(app, vec![], Some(&shot("review"))).0;
        text(&screen, "Source field    events[1].time");
        text(&screen, "Source event    Land    0.75 s");
        assert!(text(&screen, "Revert Field").y < h as f32 - 30.);
        let duplicate = events(&[("Land", 0.625), ("Land", 0.75)]);
        super::slots::components(&tmp.0, [duplicate, source.clone()]);
        press(w, &mut frame, app, "Revert Field", None);
        assert!(app.state.world().world_data() == before && !app.state.can_undo());
        press(w, &mut frame, app, "time (s)", None);
        let blocked = frame(app, vec![], Some(&shot("blocked"))).0;
        assert!(visible_text(&blocked, "Revert Field").is_none());
        super::slots::components(&tmp.0, [source.clone(), source]);
        for label in ["time (s)", "time (s)", "Revert Field"] {
            press(w, &mut frame, app, label, None);
        }
        frame(app, vec![], None);
        frame(app, vec![], Some(&shot("restored")));
        let world = app.state.world();
        assert_eq!(
            world
                .get::<Animator>(world.key(id(23)).unwrap())
                .unwrap()
                .events,
            events(&[("Land", 0.75), ("Jump", 0.25)]).events
        );
        press(w, &mut frame, app, "Undo", None);
        assert!(app.state.world().world_data() == before);
    }
}
