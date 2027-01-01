use super::*;
use crate::scene_ops::draft::{Choice, Destination, Outcome, Review as Leave};

#[test]
fn review_session_replacing_the_plan_retires_old_confirmation() {
    let (dir, mut state) = project();
    rename(&mut state, "Updated");
    let files = snapshot(&dir.0);
    let old = state.preview_prefab().unwrap();
    let latest = state.preview_prefab().unwrap();
    assert!(
        old.commit(&mut state).is_err(),
        "Old confirmation wrote the shared prefab after refresh"
    );
    assert!(snapshot(&dir.0) == files);
    assert_eq!(latest.commit(&mut state).unwrap(), 3);
}

#[test]
fn review_session_cancelled_exit_must_not_resurrect_the_apply_action() {
    let (dir, mut state) = project();
    rename(&mut state, "Pending");
    let files = snapshot(&dir.0);
    let old = state.preview_prefab().unwrap();
    let mut close = Leave::new(Destination::Close, &mut state);
    assert!(matches!(
        close.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(
        old.commit(&mut state).is_err(),
        "Cancelled exit kept an old prefab confirmation alive"
    );
    assert!(snapshot(&dir.0) == files);
    assert!(state.is_dirty() && state.can_undo());
}

#[test]
fn review_session_hide_reuses_the_plan_but_rejects_queued_actions() {
    let (dir, mut state) = project();
    rename(&mut state, "Before hiding");
    let files = snapshot(&dir.0);
    let pending = state.preview_prefab().unwrap();
    let preview = pending.view(&state).unwrap();
    let clicked = preview.action();
    let close = preview.action();
    let plan = std::ptr::from_ref(preview.plan());
    pending.hide(&mut state).unwrap();
    assert!(clicked.commit(&mut state).is_err());
    assert!(close.close(&mut state).is_err());
    assert!(state.apply_selected_prefab().is_err());
    let restored = state.prefab_review().unwrap();
    assert!(std::ptr::eq(plan, restored.plan()));
    assert_eq!(restored.selected(), ROOT);
    assert_eq!(restored.blocked(&state), None);
    let cancel = restored.action();
    let old = restored.action();
    cancel.close(&mut state).unwrap();
    assert!(state.prefab_review().is_none());
    let retry = state.preview_prefab().unwrap();
    assert!(old.commit(&mut state).is_err());
    assert!(snapshot(&dir.0) == files);
    assert_eq!(retry.commit(&mut state).unwrap(), 3);
    assert!(state.prefab_review().is_none());
    assert!(fs::read_to_string(dir.0.join(ASSET))
        .unwrap()
        .contains("Before hiding"));
}

#[test]
fn review_session_stale_selection_and_draft_require_explicit_refresh() {
    let (dir, mut state) = project();
    rename(&mut state, "Initial");
    let files = snapshot(&dir.0);
    state.preview_prefab().unwrap().hide(&mut state).unwrap();
    state.select(Some(MIDDLE));
    let shown = state.prefab_review().unwrap();
    assert_eq!(shown.selected(), ROOT);
    assert_eq!(
        shown.blocked(&state),
        Some("Scene, selection or draft changed. Preview again.")
    );
    assert!(shown.action().commit(&mut state).is_err());
    let action = state.preview_prefab().unwrap();
    let current = action.view(&state).unwrap();
    assert_eq!(current.selected(), MIDDLE);
    assert_eq!(current.plan().members(), 3);
    rename(&mut state, "Changed");
    assert!(action.commit(&mut state).is_err());
    assert!(snapshot(&dir.0) == files);
    let updated = state.preview_prefab().unwrap();
    assert_eq!(updated.commit(&mut state).unwrap(), 3);
    let text = fs::read_to_string(dir.0.join(ASSET)).unwrap();
    assert!(text.contains("Changed") && !text.contains("Initial"));
}

#[test]
fn review_session_external_change_while_hidden_cannot_be_replanned() {
    let (dir, mut state) = project();
    rename(&mut state, "Draft");
    let action = state.preview_prefab().unwrap();
    action.hide(&mut state).unwrap();
    let path = dir.0.join(ASSET);
    let mut bytes = fs::read(&path).unwrap();
    bytes.push(b' ');
    fs::write(&path, &bytes).unwrap();
    let files = snapshot(&dir.0);
    let world = state.world().world_data();
    let restored = state.prefab_review().unwrap().action();
    let err = restored.commit(&mut state).unwrap_err();
    assert!(err.contains("files changed"), "{err}");
    assert!(state.prefab_review().is_none());
    assert!(snapshot(&dir.0) == files);
    assert_eq!(state.world().world_data(), world);
    assert!(state.is_dirty() && state.can_undo());
}

#[test]
fn review_session_failed_refresh_and_no_changes_cannot_publish() {
    let (dir, mut state) = project();
    let files = snapshot(&dir.0);
    let empty = state.preview_prefab().unwrap();
    assert_eq!(
        empty.view(&state).unwrap().blocked(&state),
        Some("No changes to apply. Root placement stays in the scene.")
    );
    assert!(empty.commit(&mut state).is_err());
    state
        .prefab_review()
        .unwrap()
        .action()
        .close(&mut state)
        .unwrap();
    rename(&mut state, "New");
    let old = state.preview_prefab().unwrap();
    let pending = dir.0.join(".xgc-prefab-apply.pending");
    fs::write(&pending, b"pending").unwrap();
    assert!(
        matches!(state.preview_prefab(),Err(reason) if reason.starts_with("Pending prefab transaction"))
    );
    assert!(state.prefab_review().is_none());
    assert!(old.commit(&mut state).is_err());
    assert_eq!(fs::read(pending).unwrap(), b"pending");
    assert!(snapshot(&dir.0) == files);
}

#[test]
fn review_session_shared_roots_and_placement_are_read_only() {
    let (dir, mut state) = project();
    let mut other = EditorState::open(dir.0.join(OTHER)).unwrap();
    let peer = other
        .instantiate_prefab_file(Path::new(ASSET), None)
        .unwrap();
    other.save().unwrap();
    rename(&mut state, "中段");
    state.set_entity_position(ROOT, [5., 2., 3.]).unwrap();
    let files = snapshot(&dir.0);
    let world = state.world().world_data();
    let history = state.undo.len();
    let action = state.preview_prefab().unwrap();
    let preview = action.view(&state).unwrap();
    let (root, placement, parent) = preview.scene_root();
    assert_eq!(root, ROOT);
    assert_eq!(placement.unwrap().position, [5., 2., 3.]);
    assert!(parent.is_none());
    assert_eq!(preview.plan().asset(), ASSET);
    let shared = preview.plan().shared_instances();
    assert!(shared
        .iter()
        .any(|r| r.scene == OTHER && r.id == peer && r.saved && !r.draft));
    assert!(shared
        .iter()
        .any(|r| r.scene == SCENE && r.id == ROOT && r.saved && r.draft));
    assert_eq!(preview.changes(Group::Changed).count(), 1);
    state.ensure_can_leave().unwrap();
    action.close(&mut state).unwrap();
    assert_eq!(state.world().world_data(), world);
    assert_eq!(state.selected(), Some(ROOT));
    assert_eq!(state.undo.len(), history);
    assert!(snapshot(&dir.0) == files);
}

#[test]
fn review_session_scene_switch_releases_even_a_hidden_preview() {
    let (dir, mut state) = project();
    let action = state.preview_prefab().unwrap();
    action.hide(&mut state).unwrap();
    let old = state.prefab_review().unwrap().action();
    let files = snapshot(&dir.0);
    state.open_scene(OTHER).unwrap();
    assert!(state.prefab_review().is_none());
    state.open_scene(SCENE).unwrap();
    state.select(Some(ROOT));
    assert!(old.commit(&mut state).is_err());
    assert!(snapshot(&dir.0) == files);
}

#[cfg(windows)]
#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，仅写三个另存的 XGame 临时工程"]
fn review_session_xgame_field_add_and_remove_only_write_the_reviewed_files() {
    use crate::play::native_tests::{assert_project_unchanged, env_path, project_files};
    use crate::scratch::Scratch;
    let project = env_path("XGC_SAVE_PROJECT");
    let input = project_files(&project);
    for (group, count) in [(Group::Changed, 3), (Group::Added, 4), (Group::Removed, 2)] {
        let folder = Scratch::new();
        let copy = folder.0.join("写回复核");
        let mut state = EditorState::load(&project, false).unwrap();
        state.save_project_as(&copy).unwrap();
        state.select(Some(ROOT));
        state.revert_selected_prefab().unwrap();
        state.save().unwrap();
        rename(&mut state, "中段");
        match group {
            Group::Added => {
                add_leaf(&mut state);
            }
            Group::Removed => {
                state.select(Some(TOP));
                state.delete_selected().unwrap();
                state.select(Some(ROOT));
            }
            Group::Changed => {}
        }
        let files = project_files(&copy);
        let draft = state.world().world_data();
        let history = state.undo.len();
        let first = state.preview_prefab().unwrap();
        let shown = first.view(&state).unwrap();
        assert_eq!(shown.plan().asset(), ASSET);
        assert_eq!(shown.plan().members(), count);
        assert!(shown.changes(group).next().is_some());
        assert!(shown.changes(Group::Changed).any(|c| matches!(c,PrefabChange::Field{component,path,after:Value::String(name),..} if component=="core.name" && path=="value" && name=="中段")));
        assert_eq!(shown.plan().writes_manifest(), group == Group::Added);
        let scene = "scenes/showcase.json";
        let writes = shown.plan().scene_writes().collect::<Vec<_>>();
        if group == Group::Removed {
            assert_eq!(writes, [(scene, &[TOP][..])]);
        } else {
            assert!(writes.is_empty());
        }
        let delayed = shown.action();
        first.hide(&mut state).unwrap();
        state
            .prefab_review()
            .unwrap()
            .action()
            .close(&mut state)
            .unwrap();
        assert!(delayed.commit(&mut state).is_err());
        assert_project_unchanged(&copy, &files);
        assert_eq!(state.world().world_data(), draft);
        assert_eq!(state.undo.len(), history);
        let action = state.preview_prefab().unwrap();
        let again = action.view(&state).unwrap().action();
        assert_project_unchanged(&copy, &files);
        assert_eq!(action.commit(&mut state).unwrap(), count);
        assert!(again.commit(&mut state).is_err());
        assert!(state.prefab_review().is_none() && state.is_dirty());
        let after = project_files(&copy);
        let mut changed = vec![ASSET];
        match group {
            Group::Added => changed.push(MANIFEST),
            Group::Removed => changed.push(scene),
            Group::Changed => {}
        }
        assert!(fs::read_to_string(copy.join(ASSET))
            .unwrap()
            .contains("中段"));
        assert_eq!(
            files.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        for (file, entry) in &files {
            if changed.iter().any(|&p| file == Path::new(p)) {
                assert!(entry.0 != after[file].0, "预期写入 {file:?}");
            } else {
                assert!(*entry == after[file], "写回波及 {file:?}");
            }
        }
        let source = xgc_store::load_prefab(&copy.join(ASSET))
            .unwrap()
            .into_flat()
            .unwrap();
        assert_eq!(source.entities.len(), count);
        assert_project_unchanged(&project, &input);
        eprintln!("{group:?}   {count} members   {changed:?}");
    }
}
