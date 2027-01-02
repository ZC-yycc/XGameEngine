use super::*;
use crate::properties::{numeric::number, Change, FieldTransaction};
use crate::{
    fixtures::{
        plugins::*,
        project::{INSTANCE_ID, SCENE},
    },
    play_log::plugins::review::Review,
    scratch::Scratch,
};
use std::fs;
use xgc_reflect::Value;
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
    let error = state.play(Default::default()).unwrap_err();
    assert!(error.contains(&failure.raw));
    let feedback = state.play_log.feedback(error);
    assert!(feedback.starts_with("Play blocked. Missing startup grant"));
    assert!(!feedback.contains(&failure.raw));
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

#[test]
fn decimal_reentry_keeps_the_saved_draft_and_redo() {
    let tmp = Scratch::new();
    let root = tmp.0.join("number");
    write_project(&root);
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(INSTANCE_ID));
    state
        .add_component(INSTANCE_ID, "behaviors.bobber")
        .unwrap();
    state.save().unwrap();
    let before = state.world().world_data();
    let edit = |s: &EditorState| {
        FieldTransaction::begin(s, Some(INSTANCE_ID), BOBBER.0, "amplitude".into())
    };
    let read = |s: &EditorState| {
        s.world()
            .get_field(INSTANCE_ID, BOBBER, "amplitude")
            .unwrap()
    };
    assert_eq!(read(&state), Value::F64(f64::from(0.6_f32)));
    edit(&state)
        .commit(&mut state, Change::Adjust(Value::F64(1.0)))
        .unwrap();
    let changed = state.world().world_data();
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && state.can_redo());
    let count = edit(&state)
        .commit(&mut state, Change::Adjust(Value::F64(0.6)))
        .unwrap();
    assert_eq!(read(&state), Value::F64(f64::from(0.6_f32)));
    assert_eq!(
        (
            count,
            state.world().revision(),
            state.is_dirty(),
            state.can_redo()
        ),
        (0, before.revision, false, true)
    );
    assert!(state.redo().unwrap());
    assert_eq!(state.world().world_data(), changed);
}

#[test]
fn bobber_decimal_steps_round_trip_with_one_undo() {
    let tmp = Scratch::new();
    let root = tmp.0.join("steps");
    write_project(&root);
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(INSTANCE_ID));
    state
        .add_component(INSTANCE_ID, "behaviors.bobber")
        .unwrap();
    state.save().unwrap();
    let before = state.world().world_data();
    let scene = fs::read(root.join(SCENE)).unwrap();
    let files = plugin_sources(&root);
    let schema = state
        .component_registry()
        .get(BOBBER)
        .unwrap()
        .fields
        .iter()
        .find(|field| field.name == "amplitude")
        .unwrap()
        .clone();
    assert_eq!(number(&schema, schema.step.unwrap()), "0.05");
    assert_eq!(schema.unit.as_deref(), Some("m"));
    let read =
        |s: &EditorState, name: &str| s.world().get_field(INSTANCE_ID, BOBBER, name).unwrap();
    let value = read(&state, "amplitude");
    assert_eq!(value, schema.default);
    let Value::F64(start) = value else {
        panic!("浮动幅度应为数值")
    };
    assert_eq!(number(&schema, start), "0.6");
    let mut edit = FieldTransaction::begin(&state, Some(INSTANCE_ID), BOBBER.0, "amplitude".into());
    for v in [f64::NAN, f64::INFINITY, f64::MAX, -0.5, 5.1] {
        assert!(edit
            .commit(&mut state, Change::Adjust(Value::F64(v)))
            .is_err());
    }
    assert_eq!(edit.commit(&mut state, Change::Step(0)).unwrap(), 0);
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty());
    assert_eq!(edit.commit(&mut state, Change::Step(1)).unwrap(), 1);
    let expected = f64::from(0.65_f32);
    assert_eq!(read(&state, "amplitude"), Value::F64(expected));
    assert_eq!(number(&schema, expected), "0.65");
    assert_eq!(read(&state, "hz"), Value::F64(0.5));
    let changed = state.world().world_data();
    assert_eq!(changed.revision, before.revision + 1);
    assert_eq!(
        edit.commit(&mut state, Change::Adjust(Value::F64(0.65)))
            .unwrap(),
        0
    );
    assert_eq!(state.world().world_data(), changed);
    assert_eq!(fs::read(root.join(SCENE)).unwrap(), scene);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(state.redo().unwrap());
    state.save().unwrap();
    assert_eq!(
        EditorState::open(&root).unwrap().world().world_data(),
        changed
    );
    assert_eq!(plugin_sources(&root), files);
}

#[test]
fn mixed_decimal_edits_only_count_members_that_actually_change() {
    let tmp = Scratch::new();
    let root = tmp.0.join("mixed");
    write_project(&root);
    let mut data = load_world(&root.join(SCENE)).unwrap();
    let second = EntityId::from_raw(12);
    data.entities.push(EntityData::new(second));
    save_world(&root.join(SCENE), &data).unwrap();
    let mut state = EditorState::open(&root).unwrap();
    for entity in [INSTANCE_ID, second] {
        state.add_component(entity, "behaviors.bobber").unwrap();
    }
    state
        .edit_field(INSTANCE_ID, BOBBER.0, "amplitude", Value::F64(5.0))
        .unwrap();
    state.select_many(vec![INSTANCE_ID, second]);
    let before = state.world().world_data();
    let mut edit = FieldTransaction::begin(&state, None, BOBBER.0, "amplitude".into());
    assert_eq!(edit.commit(&mut state, Change::Step(1)).unwrap(), 0);
    assert_eq!(edit.commit(&mut state, Change::Step(0)).unwrap(), 0);
    assert_eq!(state.world().world_data(), before);
    let reset = || Change::Adjust(Value::F64(0.6));
    assert_eq!(edit.commit(&mut state, reset()).unwrap(), 1);
    let changed = state.world().world_data();
    assert_eq!(edit.commit(&mut state, reset()).unwrap(), 0);
    assert_eq!(state.world().world_data(), changed);
    assert_eq!(edit.commit(&mut state, Change::Step(1)).unwrap(), 2);
    for entity in [INSTANCE_ID, second] {
        assert_eq!(
            state.world().get_field(entity, BOBBER, "amplitude"),
            Some(Value::F64(f64::from(0.65_f32)))
        );
    }
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}

#[test]
#[ignore = "从 XGC_COMPONENT_PROJECT 只读复制已准备的 XGame，未授权时不加载原生库"]
fn xgame_plugin_steps_save_only_the_component_scene_without_trust() {
    use crate::play::native_tests::{self, assert_project_unchanged, project_files};
    let source = native_tests::env_path("XGC_COMPONENT_PROJECT");
    let tmp = Scratch::new();
    let root = tmp.0.join("XGame");
    let originals = project_files(&source);
    for (relative, (bytes, _)) in &originals {
        let copy = root.join(relative);
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::write(copy, bytes).unwrap();
    }
    let scene = root.join(native_tests::SCENE);
    let mut state = EditorState::open(&scene).unwrap();
    let disk = project_files(&root);
    let before = state.world().world_data();
    let spinner = native_tests::SPINNER;
    let speed = |state: &EditorState| state.world().get_field(spinner, SPINNER, "speed").unwrap();
    assert_eq!(speed(&state), Value::F64(75.));
    state.select(Some(spinner));
    let mut drag = FieldTransaction::begin(&state, Some(spinner), SPINNER.0, "speed".into());
    for (steps, expected) in [(2, 85.), (10, 135.)] {
        assert_eq!(drag.commit(&mut state, Change::Step(steps)).unwrap(), 1);
        assert_eq!(speed(&state), Value::F64(expected));
    }
    let changed = state.world().world_data();
    assert_eq!(changed.revision, before.revision + 2);
    let denied = state.play(Default::default()).unwrap_err();
    assert!(denied.contains("native_plugins"), "{denied}");
    assert!(!state.is_playing());
    assert_eq!(state.world().world_data(), changed);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
    assert!(state.redo().unwrap());
    assert_eq!(state.world().world_data(), changed);
    assert_project_unchanged(&root, &disk);
    state.save().unwrap();
    assert!(!state.is_dirty());
    assert_eq!(load_world(&scene).unwrap(), changed);
    let mut reopened = EditorState::open(&scene).unwrap();
    assert_eq!(speed(&reopened), Value::F64(135.));
    assert_eq!(reopened.world().world_data(), changed);

    // 换到 #9。场景修订已前进，实体修订仍是原值，单次提交后两者应指向同一笔修改。
    let baseline = fs::read(&scene).unwrap();
    let bobber = native_tests::BOBBER;
    reopened.select(Some(bobber));
    let mut field = FieldTransaction::begin(&reopened, Some(bobber), BOBBER.0, "amplitude".into());
    assert_eq!(field.commit(&mut reopened, Change::Step(1)).unwrap(), 1);
    let edited = reopened.world().world_data();
    assert_eq!(edited.revision, changed.revision + 1);
    assert!(reopened.undo().unwrap());
    assert_eq!(reopened.world().world_data(), changed);
    assert!(reopened.redo().unwrap());
    assert_eq!(fs::read(&scene).unwrap(), baseline);
    reopened.save().unwrap();
    let saved = EditorState::open(&scene).unwrap();
    assert_eq!(saved.world().world_data(), edited);
    assert_eq!(
        saved.world().get_field(bobber, BOBBER, "amplitude"),
        Some(Value::F64(f64::from(0.65_f32)))
    );
    assert_eq!(
        saved.world().get_field(bobber, BOBBER, "hz"),
        Some(Value::F64(0.5))
    );
    // 完整核对文件集合与写入时间，连其他关卡、库、清单和元数据的等值重写也不能漏过。
    let after = project_files(&root);
    assert_eq!(
        after.keys().collect::<Vec<_>>(),
        disk.keys().collect::<Vec<_>>()
    );
    for (path, previous) in &disk {
        if path == std::path::Path::new(native_tests::SCENE) {
            assert_ne!(after[path].0, previous.0);
        } else {
            assert!(after[path] == *previous, "意外修改 {path:?}");
        }
    }
    assert_project_unchanged(&source, &originals);
    if let Some(out) = std::env::var_os("XGC_PLUGIN_STEP_OUTPUT") {
        let out = std::path::PathBuf::from(out);
        fs::create_dir(&out).unwrap();
        fs::write(out.join("before.json"), baseline).unwrap();
        fs::copy(scene, out.join("after.json")).unwrap();
    }
}
