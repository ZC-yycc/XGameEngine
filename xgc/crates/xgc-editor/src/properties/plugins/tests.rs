use super::*;
use crate::{
    fixtures::{
        plugins::*,
        project::{INSTANCE_ID, SCENE},
    },
    play_log::plugins::review::Review,
    scratch::Scratch,
};
use std::fs;
use xgc_store::{load_world, save_world};
use xgc_world::{ComponentData, EntityData};

const BOBBER: ComponentId = ComponentId(0x8000_0002);

#[test]
fn registry_tracks_owner_fields_and_only_current_instances() {
    let dir = Scratch::new();
    let root = dir.0.join("owners");
    write_project(&root);
    prepend_other(&root);
    let mut data = load_world(&root.join(SCENE)).unwrap();
    for id in [12, 7] {
        let mut second = EntityData::new(EntityId::from_raw(id));
        second.components.push(ComponentData {
            component: BOBBER,
            fields: vec![],
        });
        data.entities.push(second);
    }
    save_world(&root.join(SCENE), &data).unwrap();
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(INSTANCE_ID));
    let source = Source::find(&state, SPINNER.0).unwrap();
    assert_eq!(source.index, 1);
    assert_eq!(source.name, "behaviors-demo");
    assert_eq!(source.declaration.library, LIBRARY);
    assert_eq!(source.declaration.metadata, METADATA);
    for query in ["plugin", "behaviors-demo", "匀速旋转", "behaviors.dll"] {
        assert!(source.matches(query));
    }
    let speed = &source.schema.fields[0];
    assert!(field_matches(speed, "反向") && field_matches(speed, "°/s"));
    assert_eq!(speed.default.as_f32(), Some(75.));
    let mut details = source
        .open(&state, INSTANCE_ID, Default::default())
        .unwrap();
    assert_eq!(
        source.schemas().map(|s| s.id).collect::<Vec<_>>(),
        [SPINNER.0, BOBBER.0]
    );
    let unrelated = state
        .component_registry()
        .f32_schemas()
        .find(|s| s.name == "behaviors.spin")
        .unwrap();
    details.select(&state, ComponentId(unrelated.id));
    assert_eq!(details.viewing(), SPINNER);
    assert_eq!(details.instances(&state)[0].0, INSTANCE_ID);
    details.select(&state, BOBBER);
    assert_eq!(
        details
            .instances(&state)
            .iter()
            .map(|(id, _)| id.raw())
            .collect::<Vec<_>>(),
        [7, 12]
    );
    let failure = details.grant.as_ref().unwrap_err();
    assert_eq!(failure.missing, [0, 1]);
    assert_eq!(failure.reason, "2 missing startup grants");
    fs::write(root.join("one.dll"), b"changed").unwrap();
    assert!(details.files.is_ok());
    details.verify(&state);
    assert!(details.files.as_ref().unwrap_err().contains("one.dll"));
    fs::write(root.join("one.dll"), b"other").unwrap();
    details.verify(&state);
    assert!(details.files.is_ok());
    assert!(!state.can_undo() && !state.is_dirty());
    state.select(None);
    assert!(details.source(&state).is_none() && details.instances(&state).is_empty());
}

#[test]
fn rejection_report_rechecks_original_files_without_changing_permission() {
    let dir = Scratch::new();
    let root = dir.0.join("denied");
    write_project(&root);
    let before = plugin_sources(&root);
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(INSTANCE_ID));
    let source = Source::find(&state, SPINNER.0).unwrap();
    let details = source
        .open(&state, INSTANCE_ID, Default::default())
        .unwrap();
    let failure = details.grant.as_ref().unwrap_err();
    assert_eq!(failure.reason, "Missing startup grant");
    assert_eq!(
        failure.raw,
        NativePluginTrust::default()
            .check(&source.project.manifest().native_plugins)
            .unwrap_err()
    );
    assert!(state
        .play(Default::default())
        .unwrap_err()
        .contains(&failure.raw));
    assert!(!state.is_playing());
    let issue = state.play_log.entries.back().unwrap().1.clone();
    assert_eq!(issue.message, failure.reason);
    let mut review = Review::new(&state, Default::default(), issue);
    let original = review.report();
    for token in [
        LIBRARY,
        METADATA,
        "Missing startup grant",
        "Plugin files match",
        "Direct imports",
    ] {
        assert!(original.contains(token));
    }
    fs::write(root.join(LIBRARY), b"unexpected").unwrap();
    review.verify(&state);
    assert!(review.report().contains("SHA-256 mismatch"));
    assert_eq!(review.items[0].imports, "Direct imports unavailable");
    fs::write(root.join(LIBRARY), AN_INVALID_LIBRARY).unwrap();
    review.verify(&state);
    assert_eq!(review.report(), original);
    assert_eq!(plugin_sources(&root), before);
    assert!(state.play(Default::default()).is_err());
    assert!(!state.is_dirty() && !state.can_undo());
    let mut reopened = EditorState::open(&root).unwrap();
    reopened.select(Some(INSTANCE_ID));
    fs::write(root.join(LIBRARY), b"unexpected").unwrap();
    review.verify(&reopened);
    assert!(!review.current(&reopened) && details.source(&reopened).is_none());
    assert_eq!(review.report(), original);
}

#[test]
fn external_guard_plugin_review_rejects_a_different_game_with_identical_files() {
    let tmp = Scratch::new();
    let root = tmp.0.join("test");
    write_project(&root);
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(INSTANCE_ID));
    let source = Source::find(&state, SPINNER.0).unwrap();
    let mut details = source
        .open(&state, INSTANCE_ID, Default::default())
        .unwrap();
    assert!(state.play(Default::default()).is_err());
    let issue = state.play_log.entries.back().unwrap().1.clone();
    let mut review = Review::new(&state, Default::default(), issue);
    assert!(review.checked.is_ok() && details.files.is_ok());
    crate::fixtures::replace_game(&root);
    let before = plugin_sources(&root);
    review.verify(&state);
    details.verify(&state);
    assert!(
        review.checked.is_err(),
        "启动诊断把原工程的拒载记录套到了新工程"
    );
    assert!(details.files.is_err(), "插件复核没有区分同址的两个工程");
    assert_eq!(review.items[0].imports, "Direct imports unavailable");
    assert!(plugin_sources(&root) == before);
}
