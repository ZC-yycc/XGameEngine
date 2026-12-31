use super::*;
use xgc_reflect::{Component, Value};
use xgc_world::Transform;

fn fixture() -> (EditorState, EntityId, EntityId) {
    let mut world = World::new();
    let mut spawn = || {
        let key = world.spawn((
            ParticleEmitter::default(),
            Transform::default(),
            GlobalTransform::default(),
        ));
        world.entity(key).unwrap()
    };
    let a = spawn();
    let b = spawn();
    let mut state = EditorState::new(world);
    state.select(Some(a));
    (state, a, b)
}

fn preview(state: &EditorState) -> Preview {
    let (entity, emitter, pose) = selected(state).unwrap();
    Preview::new(state, entity, emitter, pose)
}

#[test]
fn seek_shares_a_frame_budget_and_rewinds_without_editing() {
    let (state, _, _) = fixture();
    let before = state.world().world_data();
    let mut p = preview(&state);
    p.seek(1, false);
    p.advance(1, 0., false);
    let first = p.quads().to_vec();
    assert_eq!(first.len(), 1);
    p.seek(16, false);
    assert_eq!(p.advance(2, 0., false), Some(Duration::ZERO));
    assert_eq!(p.frame(), 13);
    p.advance(2, 0.5, false);
    p.advance(1, 0.5, false);
    assert_eq!(p.frame(), 13);
    p.advance(3, 1., true);
    assert_eq!(p.frame(), 13);
    assert_eq!(p.advance(4, 2., false), None);
    assert_eq!(p.frame(), 16);
    p.seek(1, false);
    p.advance(5, 3., false);
    assert_eq!(p.quads(), first);
    assert!(state.particle_quads().is_empty());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn paused_or_late_input_does_not_add_elapsed_time() {
    let (state, _, _) = fixture();
    let mut p = preview(&state);
    p.seek(0, true);
    for (i, now) in [1., 0., 1., f64::NAN, 10.].into_iter().enumerate() {
        p.advance(i as u64, now, false);
        assert_eq!(p.frame(), 0);
    }
    p.advance(5, 10.02, false);
    assert_eq!(p.frame(), 1);
    p.advance(6, 20., true);
    p.advance(7, 30., false);
    assert_eq!(p.frame(), 1);
}

#[test]
fn replay_edits_at_paused_frame_and_drop_reused_scene_identity() {
    let (mut state, a, _) = fixture();
    let mut p = preview(&state);
    p.seek(1, false);
    p.advance(1, 0., false);
    let before = p.quads().to_vec();
    let mut current = Some(p);
    state
        .edit_field(
            a,
            ParticleEmitter::ID.0,
            "config",
            Value::String("(shape:Point)".into()),
        )
        .unwrap();
    assert!(Preview::sync(&mut current, &state));
    current.as_mut().unwrap().advance(2, 1., false);
    assert_eq!(current.as_ref().unwrap().frame(), 1);
    assert!(state.undo().unwrap());
    assert!(Preview::sync(&mut current, &state));
    current.as_mut().unwrap().advance(3, 2., false);
    assert_eq!(current.as_ref().unwrap().quads(), before);
    let (other, _, _) = fixture();
    Preview::sync(&mut current, &other);
    assert!(current.is_none());
}

#[test]
fn drafts_follow_inspected_entity_and_reject_stale_text_before_apply() {
    let (mut state, a, b) = fixture();
    let before = state.world().world_data();
    let mut drafts = Drafts::default();
    drafts.edit(&state, "(drag:".into());
    assert!(drafts.take_valid(&state).is_none());
    drafts.edit(&state, "(drag:1.5)".into());
    state.toggle_inspector_pin();
    state.select(Some(b));
    assert_eq!(drafts.current(&state).unwrap().text, "(drag:1.5)");
    state.toggle_inspector_pin();
    assert!(drafts.current(&state).is_none());
    drafts.edit(&state, "(drag:0.2)".into());
    drafts.cancel(&state);
    assert!(drafts.current(&state).is_none());
    assert!(!state.can_undo());
    state.select(Some(a));
    let change = |s: &mut EditorState, text: String| {
        s.edit_field(a, ParticleEmitter::ID.0, "config", Value::String(text))
            .unwrap()
    };
    change(&mut state, "(drag:0.8)".into());
    assert!(drafts.take_valid(&state).is_none());
    assert!(state.undo().unwrap());
    let raw = drafts.take_valid(&state).unwrap();
    assert_eq!(raw, "(drag:1.5)");
    change(&mut state, raw);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(drafts.current(&state).is_none());
    drafts.edit(&state, "(drag:0.3)".into());
    let (other, _, _) = fixture();
    assert!(drafts.current(&other).is_none() && drafts.take_valid(&other).is_none());
}
