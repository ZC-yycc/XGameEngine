use super::*;

#[test]
fn copy_session_replacing_the_destination_retires_a_queued_confirmation() {
    let (source, mut state) = draft();
    let other = Scratch::new();
    let old = other.0.join("old");
    let new = other.0.join("new");
    let before = state.world().world_data();
    let pending = state.review_project_copy(&old).unwrap();
    let current = state.review_project_copy(&new).unwrap();
    assert!(
        pending.commit(&mut state).is_err(),
        "The old button switched the project to a retired destination"
    );
    assert!(!old.exists() && !new.exists());
    assert_eq!(state.world().world_data(), before);
    assert_eq!(
        state.project_root().unwrap().canonicalize().unwrap(),
        source.0.canonicalize().unwrap()
    );
    assert!(state.can_undo() && state.is_dirty());
    current.commit(&mut state).unwrap();
    assert!(new.join("project.xgc").is_file());
    assert!(!old.exists());
}

#[test]
fn copy_session_failed_recheck_cannot_fall_back_to_the_last_plan() {
    let (_source, mut state) = draft();
    let other = Scratch::new();
    let target = other.0.join("old");
    let pending = state.review_project_copy(&target).unwrap();
    assert!(state.review_project_copy(&other.0).is_err());
    assert!(
        pending.commit(&mut state).is_err(),
        "A failed review left the previous plan live"
    );
    assert!(!target.exists());
    assert!(state.can_undo() && state.is_dirty());
}

#[test]
fn copy_session_cancelled_exit_does_not_restore_permission_to_switch() {
    let (_source, mut state) = draft();
    let other = Scratch::new();
    let target = other.0.join("copy");
    let pending = state.review_project_copy(&target).unwrap();
    let mut exit = Review::new(Destination::Close, &mut state);
    assert!(matches!(
        exit.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(
        pending.commit(&mut state).is_err(),
        "An old confirmation survived closing the window"
    );
    assert!(!target.exists() && state.is_dirty() && state.can_undo());
}

#[test]
fn copy_session_non_entry_scene_keeps_its_draft_and_reserves_new_ids_in_the_copy() {
    use crate::assets_ops::browser::Browser;
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("另一份 首帧");
    let mut state = EditorState::open(&source.0).unwrap();
    state.open_scene("empty.json").unwrap();
    let id = state.spawn_entity("草稿").unwrap();
    state.edit_placement_path("old".into());
    let mut assets = Browser::open(&state).unwrap();
    let snapshot = || {
        ["empty.json", "showcase.json", "project.xgc"]
            .map(|file| fs::read(source.0.join(file)).unwrap())
    };
    let original = snapshot();
    let pending = state.review_project_copy(&target).unwrap();
    let plan = pending.commit(&mut state).unwrap();
    assert_ne!(
        plan.game_id(),
        &load_project(&source.0.join("project.xgc")).unwrap().game_id
    );
    assert_eq!(
        plan.game_id(),
        &load_project(&target.join("project.xgc")).unwrap().game_id
    );
    assert!(state.project_copy().is_none() && pending.commit(&mut state).is_err());
    assert!(state.placement().path().is_empty() && assets.refresh(&state).is_err());
    assert_eq!(state.current_scene(), Some("empty.json"));
    assert_eq!(
        state.path().unwrap().canonicalize().unwrap(),
        target.join("empty.json").canonicalize().unwrap()
    );
    assert!(state.world().key(id).is_some());
    assert!(!state.can_undo() && !state.can_redo() && !state.is_dirty());
    let next = state.spawn_entity("仅副本").unwrap();
    assert_ne!(next, id);
    state.save().unwrap();
    let mut reopened = EditorState::open(&target).unwrap();
    assert_eq!(reopened.current_scene(), Some("showcase.json"));
    reopened.open_scene("empty.json").unwrap();
    assert_eq!(reopened.world().world_data(), state.world().world_data());
    assert_eq!(snapshot(), original);
}

#[test]
fn copy_session_parent_browser_cancels_to_manual_path_and_preview_without_writing() {
    let (_source, mut state) = draft();
    let other = Scratch::new();
    state.save_project_as(other.0.join("星光")).unwrap();
    let manual = other.0.join("手填");
    let action = state.open_project_copy().unwrap();
    let browse = action.browse(&mut state).unwrap();
    let parent = &browse.view(&state).unwrap().browser().unwrap().folder;
    assert_eq!(
        parent.canonicalize().unwrap(),
        other.0.canonicalize().unwrap()
    );
    let form = browse.use_folder(&mut state).unwrap();
    assert_eq!(
        form.view(&state)
            .unwrap()
            .destination()
            .file_name()
            .unwrap(),
        "星光-Copy"
    );
    let form = form.set_destination(&mut state, manual.clone()).unwrap();
    let preview = form.review(&mut state).unwrap();
    let id = preview
        .view(&state)
        .unwrap()
        .review()
        .unwrap()
        .plan()
        .game_id()
        .clone();
    let browse = preview.browse(&mut state).unwrap();
    assert!(!browse.can_save(&state));
    assert!(browse.commit(&mut state).is_err());
    let invalid = browse.read_folder(&mut state, manual.clone()).unwrap();
    assert!(invalid.view(&state).unwrap().browser().unwrap().error);
    assert!(invalid.use_folder(&mut state).is_err());
    invalid.cancel(&mut state).unwrap();
    let form = state.project_copy().unwrap();
    assert!(form.browser().is_none());
    assert_eq!(form.destination(), manual);
    assert_eq!(form.review().unwrap().plan().game_id(), &id);
    let action = form.action().unwrap();
    assert!(preview.commit(&mut state).is_err());
    action.hide(&mut state).unwrap();
    assert!(state.project_copy().unwrap().action().is_none());
    let action2 = state.open_project_copy().unwrap();
    assert!(action.commit(&mut state).is_err() && action2.can_save(&state));
    assert_eq!(action2.view(&state).unwrap().destination(), manual);
    action2.cancel(&mut state).unwrap();
    assert!(state.project_copy().is_none());
    assert!(!manual.exists() && !other.0.join("星光-Copy").exists());
}

#[test]
fn copy_session_edits_and_occupied_destination_keep_original_history() {
    let (source, mut state) = draft();
    let other = Scratch::new();
    let target = other.0.join("copy");
    let original = fs::read(source.0.join("showcase.json")).unwrap();
    let pending = state.review_project_copy(&target).unwrap();
    state
        .set_entity_position(EntityId::from_raw(22), [-5., 0.5, 0.])
        .unwrap();
    let edited = state.world().world_data();
    assert!(!pending.can_save(&state));
    assert!(pending.commit(&mut state).is_err() && !target.exists());
    let pending = state.review_project_copy(&target).unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(target.join("existing.txt"), "keep").unwrap();
    assert!(pending.commit(&mut state).is_err());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    assert_eq!(fs::read(target.join("existing.txt")).unwrap(), b"keep");
    assert!(state.can_undo() && state.is_dirty());
    assert_eq!(edited, state.world().world_data());
    assert_eq!(fs::read(source.0.join("showcase.json")).unwrap(), original);
}

#[test]
fn copy_session_same_length_replacement_requires_a_fresh_inventory() {
    let (source, mut state) = draft();
    let other = Scratch::new();
    let target = other.0.join("copy");
    let resource = "Resources/scene.txt";
    let file = source.0.join(resource);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "111").unwrap();
    let pending = state.review_project_copy(&target).unwrap();
    fs::write(&file, "222").unwrap();
    assert!(pending.commit(&mut state).is_err());
    assert!(!target.exists() && state.is_dirty() && state.can_undo());
    let form = state.project_copy().unwrap();
    assert!(form.review().is_none());
    let checked = form.action().unwrap().review(&mut state).unwrap();
    assert!(pending.commit(&mut state).is_err());
    checked.commit(&mut state).unwrap();
    assert_eq!(fs::read(target.join(resource)).unwrap(), b"222");
}

#[test]
fn copy_session_draft_consent_is_specific_to_one_review() {
    let (source, mut state) = draft();
    let other = Scratch::new();
    let target = other.0.join("copy");
    let file = source.0.join("showcase.json");
    let mut external = fs::read(&file).unwrap();
    external.push(b' ');
    fs::write(&file, &external).unwrap();
    assert!(state.save_project_as(&target).is_err());
    let check = state.review_project_copy(&target).unwrap();
    assert!(check.current(&state) && !check.can_save(&state));
    let consent = check.use_draft(&mut state, true).unwrap();
    assert!(consent.can_save(&state) && check.commit(&mut state).is_err());
    let check = consent.review(&mut state).unwrap();
    assert!(!check.view(&state).unwrap().review().unwrap().using_draft());
    assert!(!check.can_save(&state) && consent.commit(&mut state).is_err());
    check.cancel(&mut state).unwrap();
    assert!(check.commit(&mut state).is_err() && !target.exists());
    assert_eq!(external, fs::read(file).unwrap());
    assert!(state.is_dirty() && state.can_undo());
}

#[test]
fn copy_session_play_and_scene_switch_retire_actions() {
    let source = static_project();
    let mut state = EditorState::open(&source.0).unwrap();
    let other = Scratch::new();
    let dest = other.0.join("copy");
    let pending = state.review_project_copy(&dest).unwrap();
    state.play(Default::default()).unwrap();
    assert!(state.open_project_copy().is_err());
    state.stop();
    assert!(pending.commit(&mut state).is_err());
    let pending = state.review_project_copy(&dest).unwrap();
    state.open_scene("empty.json").unwrap();
    assert!(pending.commit(&mut state).is_err());
    assert!(state.project_copy().is_none() && !dest.exists());
}

#[cfg(windows)]
#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，检查已准备的 XGame 原生工程与插件副本"]
fn copy_session_xgame_inventory_and_reopened_draft_match_the_preview() {
    use crate::play::native_tests::{assert_project_unchanged, env_path, project_files};
    use xgc_store::project::CopyKind;
    let project = env_path("XGC_SAVE_PROJECT");
    let input = project_files(&project);
    let folder = Scratch::new();
    let copy = folder.0.join("独立工程");
    let mut state = EditorState::load(&project, false).unwrap();
    state
        .set_entity_position(EntityId::from_raw(25), [0., 0., 1.5])
        .unwrap();
    let draft = state.world().world_data();
    let action = state.review_project_copy(&copy).unwrap();
    let preview = action.view(&state).unwrap().review().unwrap();
    assert!(preview.free_space().is_some() && action.can_save(&state));
    assert_ne!(
        preview.plan().game_id(),
        &load_project(&project.join("project.xgc")).unwrap().game_id
    );
    let game = preview.plan().game_id().clone();
    action.hide(&mut state).unwrap();
    let reopened = state.open_project_copy().unwrap();
    assert_eq!(
        reopened
            .view(&state)
            .unwrap()
            .review()
            .unwrap()
            .plan()
            .game_id(),
        &game
    );
    assert!(!copy.exists() && action.commit(&mut state).is_err());
    assert_project_unchanged(&project, &input);
    let plan = reopened.commit(&mut state).unwrap();
    assert_eq!(state.scenes().len(), 4);
    assert_eq!(state.world().world_data(), draft);
    assert!(!state.is_dirty() && !state.can_undo());
    let mut total = 0;
    let mut drafts = 0;
    let mut files = 0;
    for (path, kind, bytes) in plan.entries() {
        let target = copy.join(path);
        match kind {
            CopyKind::Skip => {
                assert!(!target.exists(), "{path:?}");
                continue;
            }
            CopyKind::Folder => {
                assert!(target.is_dir());
                continue;
            }
            CopyKind::File => {
                files += 1;
                assert_eq!(
                    fs::read(project.join(path)).unwrap(),
                    fs::read(&target).unwrap(),
                    "{path:?}"
                );
            }
            CopyKind::Manifest => assert_eq!(load_project(&target).unwrap().game_id, game),
            CopyKind::Draft => drafts += 1,
        }
        assert_eq!(fs::metadata(&target).unwrap().len(), bytes, "{target:?}");
        total += bytes;
    }
    assert_eq!(drafts, 1);
    assert!(files > 0);
    assert_eq!(total, plan.bytes());
    let loaded = EditorState::open(&copy).unwrap();
    assert_eq!(loaded.world().world_data(), draft);
    assert_eq!(loaded.scenes().len(), 4);
    assert_project_unchanged(&project, &input);
    eprintln!("copy files={files} drafts={drafts} bytes={total} scenes=4");
}
