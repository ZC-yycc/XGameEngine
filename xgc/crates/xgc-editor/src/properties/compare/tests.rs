use super::*;

#[test]
fn runtime_fields_keep_map_keys_distinct_from_list_and_variant_paths() {
    let values = Value::Map(BTreeMap::from([
        (
            "a.b".to_string(),
            Value::List(vec![Value::Enum {
                variant: "Ready".to_owned(),
                payload: Box::new(Value::String("起点".into())),
            }]),
        ),
        ("b".to_string(), Value::List(vec![])),
    ]));
    let changed = Value::Map(BTreeMap::from([
        (
            "a.b".to_string(),
            Value::List(vec![Value::Enum {
                variant: "Done".to_owned(),
                payload: Box::new(Value::String("終点".into())),
            }]),
        ),
        ("b".to_string(), Value::List(vec![])),
    ]));
    let mut table = Rows::new();
    leaves(&mut table, 0, 42, "items".into(), &values);
    leaves(&mut table, 1, 42, "items".into(), &changed);
    assert_eq!(table.len(), 3);
    let key = FieldPath::key_segment("a.b");
    for (variant, side, raw) in [("Ready", 0, "起点"), ("Done", 1, "終点")] {
        let both = table[&(42, format!("items{key}[0].{variant}"))];
        assert_eq!(both[side], Some(&Value::String(raw.into())));
        assert!(both[1 - side].is_none());
    }
    assert_eq!(table.values().filter(|[a, b]| a == b).count(), 1);
}

use crate::{
    fixtures::{
        play::{fixture, ID},
        static_project,
    },
    scratch::Scratch,
};
use xgc_world::{Component, Transform, World};

fn paused(code: &str) -> (Scratch, EditorState) {
    let tmp = static_project();
    fixture(&tmp.0, code);
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(ID));
    state
        .edit_field(ID, Transform::ID.0, "position", Value::Vec3([7., 0., 0.]))
        .unwrap();
    assert!(Comparison::open(&state).is_none());
    state.play(Default::default()).unwrap();
    assert!(Comparison::open(&state).is_none());
    state.pause();
    (tmp, state)
}

#[test]
fn draft_filter_copy_step_and_session_keep_the_original_draft() {
    let (tmp, mut state) = paused("local n=0; function update(ctx) n=n+1; set_pos(ctx,n,0,0) end");
    let path = tmp.0.join("showcase.json");
    let bytes = std::fs::read(&path).unwrap();
    let draft = state.world.world_data();
    state.toggle_inspector_pin();
    let mut panel = Comparison::open(&state).unwrap();
    state.select(None);
    for n in 1..=2 {
        state.step().unwrap();
        let live = state.inspector();
        let snapshot = panel.snapshot(&state, &live).unwrap();
        assert_eq!(snapshot.step, n);
        assert_eq!(snapshot.origin, Origin::Edit);
        panel.query = " PoSiTion ".into();
        let rows = panel
            .visible(snapshot.rows(), snapshot.origin)
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 1);
        let ((_, name), [before, now]) = &rows[0];
        assert_eq!(name, "core.transform.position");
        assert_eq!(copy_value(before.unwrap()), "[7, 0, 0]");
        assert_eq!(copy_value(now.unwrap()), format!("[{n}, 0, 0]"));
        panel.query = "scale".into();
        assert_eq!(panel.visible(snapshot.rows(), snapshot.origin).count(), 0);
        panel.changed_only = false;
        assert_eq!(panel.visible(snapshot.rows(), snapshot.origin).count(), 1);
        panel.changed_only = true;
    }
    assert_eq!(copy_value(&Value::String(String::new())), "");
    assert_eq!(copy_value(&Value::String("雪\n".into())), "雪\n");
    state.stop();
    assert_eq!(state.world().world_data(), draft);
    assert!(state.is_dirty() && state.can_undo());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    state.play(Default::default()).unwrap();
    state.pause();
    state.toggle_inspector_pin();
    assert_eq!(state.inspected(), Some(ID));
    assert!(!panel.active(&state));
}

#[test]
fn created_and_reused_numbers_never_offer_an_edit_value() {
    let (_tmp, mut state) =
        paused("function update(ctx) spawn_entity(ctx,'New','builtin://cube') end");
    state.step().unwrap();
    let (new, _) = state
        .world()
        .entity_keys()
        .find(|(id, _)| *id != ID)
        .unwrap();
    state.select(Some(new));
    let live = state.inspector();
    let panel = Comparison::open(&state).unwrap();
    let snapshot = panel.snapshot(&state, &live).unwrap();
    assert_eq!(snapshot.origin, Origin::Created);
    assert!(!snapshot.rows().is_empty());
    assert!(snapshot
        .rows()
        .values()
        .all(|[edit, play]| edit.is_none() && play.is_some()));

    let (tmp, mut state) = paused("function update(ctx) load_scene(ctx,'empty.json') end");
    let mut target = World::new();
    target.reserve_entity_ids(1);
    target.spawn((Transform {
        position: [99., 0., 0.],
        ..Default::default()
    },));
    xgc_store::save_world(&tmp.0.join("empty.json"), &target.world_data()).unwrap();
    let first = Comparison::open(&state).unwrap();
    state.step().unwrap();
    state.step().unwrap();
    state.select(Some(ID));
    let live = state.inspector();
    assert!(first.snapshot(&state, &live).is_none());
    let snapshot = Comparison::open(&state)
        .unwrap()
        .snapshot(&state, &live)
        .unwrap();
    assert_eq!(snapshot.origin, Origin::OtherScene);
    assert_eq!(
        snapshot.rows()[&(Transform::ID.0, "core.transform.position".into())],
        [None, Some(&Value::Vec3([99., 0., 0.]))]
    );
}
