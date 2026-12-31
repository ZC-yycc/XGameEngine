//! 检查工程字节、实体、引用和历史边界，不初始化窗口或输入设备。
use super::*;
mod creation;
mod naming;
use crate::{
    fixtures::{membership, model_project, static_project},
    hierarchy::{branch, rebuild},
};
use std::fs;
use xgc_world::{Parent, PrefabInstance};

fn id(raw: u64) -> EntityId {
    EntityId::from_raw(raw)
}

fn name(state: &EditorState, entity: EntityId) -> Option<&str> {
    let world = state.world();
    world
        .get::<Name>(world.key(entity)?)
        .map(|n| n.value.as_str())
}

fn copy(state: &EditorState, root: EntityId) -> Clipboard {
    let mut rows = Vec::new();
    rebuild(&mut rows, state.world());
    state.copy_branch(&branch(&rows, root)).unwrap()
}

#[test]
fn hierarchy_removal_plain_parent_and_prefab_round_trip_with_one_undo() {
    for branch in [[13, 14, 15], [22, 23, 24]] {
        let tmp = static_project();
        let mut state = EditorState::open(&tmp.0).unwrap();
        let snapshot = state.world().world_data();
        state.select(Some(EntityId::from_raw(branch[0])));
        state.delete_selected().unwrap();
        membership(&state, &branch, false);
        assert!(state.selected().is_none() && state.is_dirty());
        assert!(state.undo().unwrap() && !state.can_undo());
        assert_eq!(state.world().world_data(), snapshot);
        assert!(state.redo().unwrap());
        state.save().unwrap();
        membership(&EditorState::open(&tmp.0).unwrap(), &branch, false);
    }
}

#[test]
fn object_review_rejects_invalid_names_before_claiming_ids() {
    let tmp = model_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let before = state.world().world_data();
    let manifest = tmp.0.join("project.xgc");
    let disk = fs::read(&manifest).unwrap();
    for invalid in ["a\tb", "   ", "", "a\0"] {
        assert!(state.spawn_entity(invalid).is_err(), "{invalid:?}");
    }
    assert!(!state.can_undo());
    assert_eq!(state.world().world_data(), before);
    assert_eq!(fs::read(&manifest).unwrap(), disk);
}

#[test]
fn new_object_cancel_and_submit_keep_one_history_entry() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let manifest = tmp.0.join("project.xgc");
    let disk = fs::read(&manifest).unwrap();
    let before = state.world().world_data();
    let mut draft = ObjectDraft::begin(&state);
    draft.name = "  橋・다리  ".into();
    drop(draft);
    assert_eq!(fs::read(&manifest).unwrap(), disk);
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
    let mut draft = ObjectDraft::begin(&state);
    draft.name = "  橋・다리  ".into();
    let root = draft.create_empty(&mut state).unwrap();
    assert_eq!(state.selection(), vec![root]);
    assert_eq!(name(&state, root), Some("橋・다리"));
    assert_ne!(fs::read(&manifest).unwrap(), disk);
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
    assert!(state.redo().unwrap());
    assert_eq!(name(&state, root), Some("橋・다리"));
}

#[test]
fn model_commit_rechecks_preview_before_claim_and_persists_guid() {
    let tmp = model_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let path = "Resources/Box.glb";
    let file = tmp.0.join(path);
    let data = fs::read(&file).unwrap();
    let library = Library::collect(&tmp.0, &state.assets(), &[]);
    use crate::resource_ops::selection::{Change, Picker};
    let draft = Picker::model(&mut state, &library, Some(path)).unwrap();
    let manifest = tmp.0.join("project.xgc");
    let disk = fs::read(&manifest).unwrap();
    fs::write(&file, b"invalid").unwrap();
    assert!(draft.apply(&mut state, &library).is_err());
    assert_eq!(fs::read(&manifest).unwrap(), disk);
    assert!(!state.can_undo() && !state.is_dirty());
    fs::write(&file, data).unwrap();
    draft.edit_name(&mut state, "桥头 Kit").unwrap();
    let Change::Created(named) = draft.apply(&mut state, &library).unwrap() else {
        panic!()
    };
    assert_eq!(name(&state, named), Some("桥头 Kit"));
    assert!(state.undo().unwrap() && !state.can_undo());
    let next = Picker::model(&mut state, &library, Some(path)).unwrap();
    let Change::Created(root) = next.apply(&mut state, &library).unwrap() else {
        panic!()
    };
    assert!(state.undo().unwrap() && !state.can_undo());
    assert!(state.redo().unwrap());
    state.save().unwrap();
    let saved = EditorState::open(&tmp.0).unwrap();
    assert_eq!(name(&saved, root), Some("Box"));
    let world = saved.world();
    let key = world.key(root).unwrap();
    assert!(world.has::<GlobalTransform>(key));
    assert_eq!(
        world.get::<MeshRenderer>(key).unwrap().model,
        "guid://43b41a2008432f77ca7fbca93854f890"
    );
}

#[test]
fn replace_scene_expires_drafts_and_clipboard_only_on_success() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let mut draft = ObjectDraft::begin(&state);
    draft.name = "New object".into();
    let rename = Rename::begin(&mut state, id(13)).unwrap();
    rename.edit(&mut state, "Other").unwrap();
    let clipboard = copy(&state, id(22));
    assert!(state.open_scene("missing.json").is_err());
    rename.apply(&mut state).unwrap();
    assert!(state.undo().unwrap());
    state.open_scene("empty.json").unwrap();
    state.open_scene("showcase.json").unwrap();
    let before = state.world().world_data();
    let manifest = tmp.0.join("project.xgc");
    let disk = fs::read(&manifest).unwrap();
    assert!(rename.apply(&mut state).is_err());
    assert!(draft.create_empty(&mut state).is_err());
    assert!(state.paste_branch(&clipboard).is_err());
    assert_eq!(state.world().world_data(), before);
    assert_eq!(fs::read(&manifest).unwrap(), disk);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn rename_tracks_original_object_and_rejects_changed_name() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let draft = Rename::begin(&mut state, id(22)).unwrap();
    draft.apply(&mut state).unwrap();
    assert!(!state.can_undo());
    let stale = Rename::begin(&mut state, id(22)).unwrap();
    stale.edit(&mut state, "Stale").unwrap();
    state.select(Some(id(13)));
    state
        .edit_field(id(22), Name::ID.0, "value", Value::String("塔・탑".into()))
        .unwrap();
    assert_eq!(
        stale.apply(&mut state),
        Err("Name changed. Cancel and retry.")
    );
    assert_eq!(state.pending_rename().unwrap().1, "Stale");
    stale.cancel(&mut state).unwrap();
    assert_eq!(name(&state, id(13)), Some("Platform"));
    assert_eq!(name(&state, id(22)), Some("塔・탑"));
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(name(&state, id(22)), Some("Pillar"));
    assert!(state.redo().unwrap());
    state.save().unwrap();
    assert_eq!(
        name(&EditorState::open(&tmp.0).unwrap(), id(22)),
        Some("塔・탑")
    );
}

#[test]
fn rename_adds_missing_component_in_one_edit() {
    let mut world = World::new();
    world.spawn(());
    let mut state = EditorState::new(world);
    let draft = Rename::begin(&mut state, id(0)).unwrap();
    for invalid in ["\n", "x\ty", " "] {
        draft.edit(&mut state, invalid).unwrap();
        assert!(draft.apply(&mut state).is_err());
        assert_eq!(name(&state, id(0)), None);
        assert!(!state.can_undo());
    }
    draft.edit(&mut state, "First").unwrap();
    draft.apply(&mut state).unwrap();
    assert_eq!(name(&state, id(0)), Some("First"));
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(name(&state, id(0)), None);
}

#[test]
fn paste_keeps_prefab_identity_and_detaches_child_at_world_pose() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let before = state.world().world_data();
    let clipboard = copy(&state, id(22));
    state.select(Some(id(13)));
    let root = state.paste_branch(&clipboard).unwrap();
    let w = state.world();
    let mut rows = Vec::new();
    rebuild(&mut rows, w);
    let ids = branch(&rows, root);
    assert_eq!(ids.len(), 3);
    for (&new, old) in ids.iter().zip(22..=24) {
        assert_ne!(new, id(old));
        assert_eq!(w.prefab_root(new).unwrap(), root);
        assert_eq!(
            w.get::<PrefabInstance>(w.key(new).unwrap()),
            w.get::<PrefabInstance>(w.key(id(old)).unwrap())
        );
    }
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
    let child = copy(&state, id(24));
    let pasted = state.paste_branch(&child).unwrap();
    let w = state.world();
    let key = w.key(pasted).unwrap();
    assert!(!w.has::<Parent>(key) && !w.has::<PrefabInstance>(key));
    let pose = w.get::<GlobalTransform>(w.key(id(24)).unwrap()).unwrap();
    assert_eq!(w.get::<GlobalTransform>(key), Some(pose));
    assert_eq!(w.get::<Transform>(key).unwrap().position, pose.position);
}

#[test]
fn play_rejects_creation_clipboard_rename_and_removal() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let clipboard = copy(&state, id(13));
    let rename = Rename::begin(&mut state, id(13)).unwrap();
    rename.cancel(&mut state).unwrap();
    let before = state.world().world_data();
    state.play(Default::default()).unwrap();
    assert!(state.copy_branch(&[id(15)]).is_err());
    assert!(state.paste_branch(&clipboard).is_err());
    assert!(state.spawn_entity("New").is_err());
    assert!(Rename::begin(&mut state, id(13)).is_err());
    assert!(rename.apply(&mut state).is_err());
    assert!(state.request_removal().is_err());
    state.stop();
    assert!(!state.is_dirty() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
}
