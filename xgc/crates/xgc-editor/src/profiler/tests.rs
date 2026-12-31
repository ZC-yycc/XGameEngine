use super::*;

#[test]
fn capture_source_restart_before_the_next_frame_must_resume_recording() {
    let mut state = EditorState::new(xgc_world::World::new());
    let mut stats = Stats::default();
    state.play(Default::default()).unwrap();
    assert!(stats.begin(&state, true, false).is_some());
    stats.hold();
    let generation = state.play_scene_generation();
    state.stop();
    state.play(Default::default()).unwrap();
    assert_eq!(state.play_scene_generation(), generation);
    assert!(
        stats.begin(&state, true, false).is_some(),
        "上轮冻结状态泄漏到新试玩"
    );
}

#[test]
fn capture_source_reopening_the_same_scene_invalidates_the_previous_error() {
    let tmp = crate::fixtures::static_project();
    let state = EditorState::open(&tmp.0).unwrap();
    let mut stats = Stats::default();
    stats.sync(&state);
    stats.unavailable("Render failed");
    stats.sync(&EditorState::open(&tmp.0).unwrap());
    assert!(stats.reason.is_none(), "重开工程继承了另一会话的采集错误");
}

fn finish(stats: &mut Stats, state: &EditorState, capture: Capture) {
    let view = Camera {
        size: [1280, 720],
        stats: Default::default(),
    };
    stats.record(
        state,
        capture,
        Duration::from_micros(9),
        Residency::default(),
        Some(view),
        None,
    );
}

#[test]
fn capture_history_rolls_by_identity_and_never_synthesizes_a_second_view() {
    let state = EditorState::new(xgc_world::World::new());
    let mut stats = Stats::default();
    for _ in 0..=LIMIT {
        let capture = stats.begin(&state, true, false).unwrap();
        finish(&mut stats, &state, capture);
    }
    assert_eq!(stats.frames().len(), LIMIT);
    assert!(!stats.select(1));
    assert!(!stats.stopped());
    assert!(stats.select(2));
    let frame = stats.current().unwrap();
    assert_eq!(frame.id, 2);
    assert!(frame.game.is_some() && frame.scene.is_none());
    assert!(stats.begin(&state, true, false).is_none());
    stats.live();
    assert_eq!(stats.current().unwrap().id, LIMIT as u64 + 1);
    stats.clear();
    assert!(stats.current().is_none() && stats.stopped());
}

#[test]
fn capture_rejects_late_results_and_does_not_time_hidden_frames() {
    let state = EditorState::new(xgc_world::World::new());
    let mut stats = Stats::default();
    let old = stats.begin(&state, true, false).unwrap();
    let new = stats.begin(&state, true, false).unwrap();
    finish(&mut stats, &state, old);
    assert!(stats.current().is_none());
    finish(&mut stats, &state, new);
    assert!(stats.begin(&state, false, false).is_none());
    let capture = stats.begin(&state, true, false).unwrap();
    finish(&mut stats, &state, capture);
    assert!(stats.current().unwrap().interval.is_none());
    let capture = stats.begin(&state, true, false).unwrap();
    stats.hold();
    stats.live();
    finish(&mut stats, &state, capture);
    assert_eq!(stats.frames().len(), 2);
    let capture = stats.begin(&state, true, false).unwrap();
    stats.record(
        &state,
        capture,
        Duration::ZERO,
        Residency::default(),
        None,
        None,
    );
    assert!(stats.reason().is_some());
    let capture = stats.begin(&state, true, false).unwrap();
    finish(&mut stats, &state, capture);
    assert_eq!(stats.frames().len(), 3);
    assert!(stats.reason().is_none() && stats.current().unwrap().interval.is_none());
    let capture = stats.begin(&state, true, false).unwrap();
    let other = EditorState::new(xgc_world::World::new());
    stats.sync(&other);
    finish(&mut stats, &other, capture);
    assert!(stats.current().is_none());
}

#[test]
fn capture_drops_a_step_boundary_and_records_one_frame_per_paused_step() {
    let mut state = EditorState::new(xgc_world::World::new());
    let mut stats = Stats::default();
    state.play(Default::default()).unwrap();
    let capture = stats.begin(&state, true, false).unwrap();
    state.pause();
    finish(&mut stats, &state, capture);
    assert!(stats.current().is_none());
    let capture = stats.begin(&state, true, false).unwrap();
    state.step().unwrap();
    finish(&mut stats, &state, capture);
    assert!(stats.current().is_none());
    for _ in 0..2 {
        let capture = stats.begin(&state, true, false).unwrap();
        finish(&mut stats, &state, capture);
        let f = stats.current().unwrap();
        assert_eq!(f.step, Some(state.play_log.step));
        assert!(f.paused && f.interval.is_none());
        assert!(stats.begin(&state, true, false).is_none());
        state.step().unwrap();
    }
    assert_eq!(stats.frames().len(), 2);
}
