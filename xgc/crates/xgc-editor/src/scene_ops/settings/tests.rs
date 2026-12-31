//! 走真实会话和工程锁。重新打开时用运行态检查已提交的动作与图形设置。
use super::{read_input, Draft};
use crate::{fixtures::static_project, EditorState};
use std::fs;
use xgc_store::load_project;

#[test]
fn settings_keep_history_and_new_entity_ids_but_cannot_follow_a_reopen() {
    let root = static_project();
    let path = root.0.join("project.xgc");
    let mut state = EditorState::open(&root.0).unwrap();
    let author = state.spawn_entity("draft").unwrap();
    let before = load_project(&path).unwrap();
    let mut draft = Draft::open(&state).unwrap();
    draft.values.name = "Orion".into();
    draft.values.exposure = 0.25;
    let mut other = EditorState::open(&root.0).unwrap();
    let reserved = other.spawn_entity("other").unwrap();
    let prior = fs::read(&path).unwrap();
    assert!(draft.save(&mut other, false).is_err());
    assert!(draft.save(&mut state, true).is_err());
    assert!(draft.dirty());
    assert_eq!(fs::read(&path).unwrap(), prior);
    let change = draft.save(&mut state, false).unwrap();
    assert!(change.graphics && !change.input && !change.folders);
    let mut expected = before;
    expected.name = "Orion".into();
    expected.render.exposure = 0.25;
    expected.next_entity_id = reserved.raw() + 1;
    assert_eq!(load_project(&path).unwrap(), expected);
    assert!(!draft.dirty() && state.is_dirty() && state.can_undo());
    assert!(state.world().key(author).is_some());
    assert!(state.undo().unwrap());
    assert_eq!(load_project(&path).unwrap(), expected);
}

#[test]
fn input_and_directories_are_rechecked_on_save_and_retry() {
    let root = static_project();
    let path = root.0.join("project.xgc");
    let before = fs::read(&path).unwrap();
    let input = root.0.join("controls.ron");
    let data = r#"InputMap(actions:{"Jump":[Key(KeyJ)]},axes:{})"#;
    fs::write(&input, data).unwrap();
    let mut state = EditorState::open(&root.0).unwrap();
    let mut draft = Draft::open(&state).unwrap();
    draft.values.input = Some("controls.ron".into());
    let preview = read_input(
        state.project.as_ref().unwrap(),
        draft.values.input.as_deref().unwrap(),
    )
    .unwrap();
    assert_eq!(preview.actions["Jump"].len(), 1);
    fs::write(&input, "InputMap(").unwrap();
    assert!(draft.save(&mut state, false).is_err());
    fs::write(&input, data).unwrap();
    fs::create_dir(root.0.join("Extra")).unwrap();
    for wrong in [vec!["../".into()], vec!["Extra".into(), "Extra".into()]] {
        draft.values.search_paths = wrong;
        assert!(draft.save(&mut state, false).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    draft.values.search_paths = vec!["Extra".into()];
    let change = draft.save(&mut state, false).unwrap();
    assert!(change.input && change.folders && !change.graphics);
    let mut reopened = EditorState::open(&root.0).unwrap();
    let mut next = Draft::open(&reopened).unwrap();
    assert_eq!(next.values.search_paths, ["Extra"]);
    next.values.name = "while playing".into();
    reopened.play(Default::default()).unwrap();
    assert!(next.save(&mut reopened, false).is_err());
    let mut keys = xgc_sim::InputState::default();
    keys.keys.insert(xgc_sim::KeyCode::KeyJ);
    assert!(reopened.input_map().unwrap().action_down("Jump", &keys));
    reopened.stop();
    assert_eq!(load_project(&path).unwrap().name, "首帧");
}

#[test]
fn hidden_draft_survives_a_managed_edit_and_disk_conflict() {
    let root = static_project();
    let path = root.0.join("project.xgc");
    let mut state = EditorState::open(&root.0).unwrap();
    let mut first = Draft::open(&state).unwrap();
    let mut second = Draft::open(&state).unwrap();
    first.values.name = "First".into();
    second.values.name = "Second".into();
    first.save(&mut state, false).unwrap();
    assert!(second.save(&mut state, false).is_err());
    assert_eq!(load_project(&path).unwrap().name, "First");
    assert!(second.dirty());
    let mut draft = Draft::open(&state).unwrap();
    draft.values.name = "Unconfirmed".into();
    let mut external = load_project(&path).unwrap();
    external.name = "External".into();
    xgc_store::save_project(&path, &external).unwrap();
    let prior = fs::read(&path).unwrap();
    assert!(draft.save(&mut state, false).is_err());
    assert_eq!(draft.values.name, "Unconfirmed");
    assert_eq!(fs::read(&path).unwrap(), prior);
}
