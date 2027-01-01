//! 离开确认、文件路径和实际写入必须属于同一次请求。
use super::*;

#[test]
fn leave_session_cancelled_close_cannot_reactivate_an_earlier_discard() {
    let (root, mut state) = draft();
    let before = state.world().world_data();
    let selected = state.selected();
    let scene = root.0.join("showcase.json");
    let bytes = fs::read(&scene).unwrap();
    let mut older = Review::new(Destination::Scene("empty.json".into(), None), &mut state);
    let mut close = Review::new(Destination::Close, &mut state);
    assert!(matches!(
        close.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(
        older.decide(&mut state, Choice::Discard).is_err(),
        "The previous scene switch discarded the draft after Cancel"
    );
    assert_eq!(state.world().world_data(), before);
    assert_eq!(state.selected(), selected);
    assert!(state.is_dirty() && state.can_undo());
    assert_eq!(fs::read(scene).unwrap(), bytes);
}

#[test]
fn leave_session_repeated_close_retires_the_previous_first_save() {
    let root = Scratch::new();
    let path = root.0.join("saved-after-cancel.json");
    let mut state = EditorState::demo();
    let id = state.spawn_entity("保留").unwrap();
    let mut review = Review::new(Destination::Close, &mut state);
    let page = first_file(&mut state, &mut review);
    let pending = page.set_path(&mut state, path.clone()).unwrap();
    let mut close = Review::new(Destination::Close, &mut state);
    assert!(matches!(
        close.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(
        pending.save(&mut state).is_err(),
        "A cancelled exit still created a standalone scene"
    );
    assert!(!path.exists() && state.is_dirty() && state.can_undo());
    assert_eq!(state.selected(), Some(id));
}

#[test]
fn leave_session_first_save_must_use_the_reviewed_draft_even_when_the_page_opens_late() {
    let root = Scratch::new();
    let path = root.0.join("unreviewed.json");
    let mut state = EditorState::demo();
    state.spawn_entity("原件").unwrap();
    let mut review = Review::new(Destination::Close, &mut state);
    let page = first_file(&mut state, &mut review);
    state.spawn_entity("未复核").unwrap();
    let pending = page.set_path(&mut state, path.clone()).unwrap();
    assert!(
        pending.save(&mut state).is_err(),
        "Opening the save page recaptured an unreviewed draft"
    );
    assert!(!path.exists() && state.is_dirty() && state.can_undo());
}

#[test]
fn leave_session_play_round_trip_does_not_restore_a_discard() {
    let (_root, mut state) = draft();
    let before = state.world().world_data();
    let mut older = Review::new(Destination::Scene("empty.json".into(), None), &mut state);
    state.play(Default::default()).unwrap();
    state.stop();
    assert!(
        older.decide(&mut state, Choice::Discard).is_err(),
        "Stopping Play reused a previous discard"
    );
    assert_eq!(state.world().world_data(), before);
    assert!(state.is_dirty() && state.can_undo());
}

fn create_request(root: &Path) -> ProjectRequest {
    let mut form = crate::scene_ops::form::ProjectForm::default();
    form.drop_path(root);
    form.refresh();
    form.submit(form.press().unwrap()).unwrap()
}

#[test]
fn leave_session_first_save_cannot_occupy_its_own_new_project() {
    for existing in [false, true] {
        let scratch = Scratch::new();
        let target = scratch.0.join("NewGame");
        if existing {
            fs::create_dir(&target).unwrap();
        }
        let request = create_request(&target);
        let mut state = EditorState::demo();
        let id = state.spawn_entity("先保存").unwrap();
        let before = state.world().world_data();
        let mut review = Review::new(Destination::Switch(request), &mut state);
        let page = first_file(&mut state, &mut review);
        let path = target.join("Drafts/solo.json");
        let page = page.set_path(&mut state, path.clone()).unwrap();
        assert!(page.save(&mut state).is_err());
        assert!(
            !path.exists() && state.path().is_none(),
            "The first save occupied the folder reserved for the new project"
        );
        assert_eq!(target.exists(), existing);
        if existing {
            assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        }
        assert!(state.is_dirty() && state.can_undo());
        assert_eq!(state.selected(), Some(id));
        let outside = scratch.0.join("NewGameDrafts/solo.json");
        let page = page.set_path(&mut state, outside.clone()).unwrap();
        assert!(matches!(page.save(&mut state), Ok(Outcome::Done)));
        assert_eq!(xgc_store::load_world(&outside).unwrap(), before);
        assert_eq!(state.project_name(), Some("NewGame"));
    }
}

#[test]
fn leave_session_file_tab_returns_only_the_path_and_closes_only_after_a_successful_write() {
    for cancel in [false, true] {
        let tmp = Scratch::new();
        let file = tmp.0.join("草稿.json");
        let occupied = tmp.0.join("已有.json");
        fs::write(&occupied, "other").unwrap();
        let mut state = EditorState::demo();
        let id = state.spawn_entity("保留").unwrap();
        let mut close = Review::new(Destination::Close, &mut state);
        let page = first_file(&mut state, &mut close);
        assert!(!close.current(&state));
        assert!(matches!(page.destination(), Destination::Close));
        let blocked = page.set_path(&mut state, occupied.clone()).unwrap();
        assert!(blocked.save(&mut state).is_err() && state.is_dirty());
        assert_eq!(fs::read(&occupied).unwrap(), b"other");
        assert_eq!(state.selected(), Some(id));
        let page = blocked.set_path(&mut state, file.clone()).unwrap();
        assert!(blocked.save(&mut state).is_err() && blocked.cancel(&mut state).is_err());
        assert!(!file.exists() && state.can_undo());
        let page = if cancel {
            page.cancel(&mut state).unwrap();
            assert_eq!(state.selected(), Some(id));
            let reopened = state.open_scene_file().unwrap();
            assert!(matches!(reopened.destination(), Destination::Stay));
            assert_eq!(reopened.path(&state).unwrap(), file);
            assert!(page.save(&mut state).is_err() && !file.exists());
            state.spawn_entity("继续编辑").unwrap();
            reopened
        } else {
            page
        };
        let expected = state.world().world_data();
        let outcome = page.save(&mut state).unwrap();
        assert_eq!(matches!(outcome, Outcome::Close), !cancel);
        assert_eq!(xgc_store::load_world(&file).unwrap(), expected);
        assert!(page.save(&mut state).is_err());
        assert!(!state.is_dirty() && state.can_undo());
        let next = state.open_scene_file().unwrap();
        assert!(next.path(&state).unwrap().as_os_str().is_empty());
        next.cancel(&mut state).unwrap();
        state.spawn_entity("随后保存").unwrap();
        state.save().unwrap();
        assert_eq!(
            xgc_store::load_world(&file).unwrap(),
            state.world().world_data()
        );
    }
}

#[test]
fn leave_session_target_occupied_during_first_save_can_be_retried_or_cancelled() {
    for cancel in [false, true] {
        let root = Scratch::new();
        let target = root.0.join("工程");
        let draft = root.0.join("独立场景.json");
        let mut state = EditorState::demo();
        let id = state.spawn_entity("原件").unwrap();
        let before = state.world().world_data();
        let mut review = Review::new(Destination::Switch(create_request(&target)), &mut state);
        let page = first_file(&mut state, &mut review)
            .set_path(&mut state, draft.clone())
            .unwrap();
        fs::create_dir(&target).unwrap();
        let marker = target.join("occupied");
        fs::write(&marker, "other").unwrap();
        assert!(page.save(&mut state).is_err());
        assert!(!draft.exists() && state.is_dirty() && state.can_undo());
        assert_eq!(before, state.world().world_data());
        assert_eq!(fs::read(&marker).unwrap(), b"other");
        assert_eq!(state.selected(), Some(id));
        fs::rename(marker, root.0.join("removed")).unwrap();
        if cancel {
            page.cancel(&mut state).unwrap();
            let reopened = state.open_scene_file().unwrap();
            assert!(page.save(&mut state).is_err() && !draft.exists());
            assert!(matches!(reopened.save(&mut state), Ok(Outcome::Done)));
            assert!(state.project_name().is_none() && state.can_undo());
            assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        } else {
            assert!(matches!(page.save(&mut state), Ok(Outcome::Done)));
            assert_eq!(state.project_name(), Some("工程"));
            assert!(!state.can_undo());
        }
        assert_eq!(xgc_store::load_world(&draft).unwrap(), before);
    }
}

#[test]
fn leave_session_standalone_recovery_neither_overwrites_files_nor_exits() {
    let root = Scratch::new();
    let source = root.0.join("solo.json");
    let target = root.0.join("recovery.json");
    let mut state = EditorState::demo();
    state.save_as(&source).unwrap();
    let id = state.spawn_entity("新草稿").unwrap();
    let draft = state.world().world_data();
    fs::write(&source, "external").unwrap();
    let mut review = Review::new(Destination::Close, &mut state);
    assert!(review.decide(&mut state, Choice::Save).is_err());
    let Outcome::File(page) = review.decide(&mut state, Choice::Copy).unwrap() else {
        panic!("Expected a new scene file")
    };
    assert!(matches!(page.destination(), Destination::Stay));
    let page = page.set_path(&mut state, target.clone()).unwrap();
    fs::write(&target, "occupied").unwrap();
    assert!(page.save(&mut state).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"occupied");
    assert_eq!(state.selected(), Some(id));
    assert!(state.is_dirty() && state.can_undo());
    page.cancel(&mut state).unwrap();
    let page = state.open_scene_file().unwrap();
    assert_eq!(page.path(&state).unwrap(), target);
    fs::rename(&target, root.0.join("other.json")).unwrap();
    assert!(matches!(page.save(&mut state), Ok(Outcome::Done)));
    assert_eq!(fs::read(source).unwrap(), b"external");
    assert_eq!(xgc_store::load_world(&target).unwrap(), draft);
    assert_eq!(state.path(), Some(target.as_path()));
    assert!(!state.is_dirty() && state.can_undo());
}

#[test]
fn leave_session_repeat_close_requires_a_current_choice_and_preserves_external_changes() {
    let (root, mut state) = draft();
    let file = root.0.join("showcase.json");
    let before = state.world().world_data();
    let selected = state.selected();
    let bytes = fs::read(&file).unwrap();
    fs::write(&file, "external").unwrap();
    let mut first = Review::new(Destination::Close, &mut state);
    assert!(first.decide(&mut state, Choice::Save).is_err());
    let mut current = Review::new(Destination::Close, &mut state);
    for choice in [Choice::Save, Choice::Discard, Choice::Copy, Choice::Cancel] {
        assert!(first.decide(&mut state, choice).is_err() && current.current(&state));
    }
    assert!(current.decide(&mut state, Choice::Save).is_err());
    assert!(matches!(
        current.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(state.is_dirty() && state.can_undo());
    assert_eq!(state.selected(), selected);
    assert_eq!(state.world().world_data(), before);
    assert_eq!(fs::read(&file).unwrap(), b"external");
    fs::write(&file, &bytes).unwrap();
    for choice in [Choice::Discard, Choice::Save] {
        let mut review = Review::new(Destination::Close, &mut state);
        assert!(matches!(
            review.decide(&mut state, choice),
            Ok(Outcome::Close)
        ));
        assert!(review.decide(&mut state, choice).is_err());
        if choice == Choice::Discard {
            assert_eq!(fs::read(&file).unwrap(), bytes);
        }
    }
    assert_eq!(xgc_store::load_world(&file).unwrap(), before);
}

#[test]
fn leave_session_project_recovery_escape_preserves_path_and_requires_another_review() {
    let (root, mut state) = draft();
    let source = root.0.join("showcase.json");
    let mut external = fs::read(&source).unwrap();
    external.push(b' ');
    fs::write(&source, &external).unwrap();
    let tmp = Scratch::new();
    let copy = tmp.0.join("恢复");
    let selection = state.selected();
    let draft = state.world().world_data();
    let mut switch = Review::new(Destination::Scene("empty.json".into(), None), &mut state);
    assert!(switch.decide(&mut state, Choice::Save).is_err());
    let Outcome::ProjectCopy(form) = switch.decide(&mut state, Choice::Copy).unwrap() else {
        panic!("Expected Save Project As")
    };
    let checked = form
        .set_destination(&mut state, copy.clone())
        .unwrap()
        .review(&mut state)
        .unwrap()
        .use_draft(&mut state, true)
        .unwrap();
    let browsing = checked.browse(&mut state).unwrap();
    browsing.escape(&mut state).unwrap();
    let form = state.project_copy().unwrap().action().unwrap();
    assert!(form.can_save(&state));
    form.escape(&mut state).unwrap();
    let next = state.open_project_copy().unwrap();
    let page = next.view(&state).unwrap();
    assert_eq!(page.destination(), copy);
    assert!(page.review().is_none() && !next.can_save(&state));
    assert!(form.commit(&mut state).is_err() && !copy.exists());
    assert_eq!(state.selected(), selection);
    assert!(state.is_dirty() && state.can_undo());
    let next = next.review(&mut state).unwrap();
    assert!(!next.can_save(&state));
    next.use_draft(&mut state, true)
        .unwrap()
        .commit(&mut state)
        .unwrap();
    assert_eq!(state.current_scene(), Some("showcase.json"));
    assert_eq!(state.world().world_data(), draft);
    assert_eq!(fs::read(source).unwrap(), external);
    assert_eq!(
        xgc_store::load_world(&copy.join("showcase.json")).unwrap(),
        draft
    );
    assert!(switch.decide(&mut state, Choice::Discard).is_err());
}

#[test]
fn leave_session_authored_counts_target_and_undo_to_the_save_point() {
    let (root, mut state) = draft();
    let before = fs::read(root.0.join("showcase.json")).unwrap();
    let mut review = Review::new(Destination::Scene("empty.json".into(), None), &mut state);
    assert!(matches!(review.destination(),Destination::Scene(path,None) if path=="empty.json"));
    let location = state.project_location().unwrap();
    assert_eq!(location.name(), "首帧");
    assert_eq!(location.kind(), "Standalone");
    assert_eq!(
        Path::new(location.folder()).canonicalize().unwrap(),
        root.0.canonicalize().unwrap()
    );
    assert_eq!(state.current_scene(), Some("showcase.json"));
    let summary = &review.summary;
    assert!(summary.available);
    assert_eq!((summary.added, summary.changed, summary.removed), (0, 1, 0));
    assert!(matches!(
        review.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(state.undo().unwrap());
    assert!(!state.is_dirty() && state.can_redo());
    state.open_scene("empty.json").unwrap();
    assert_eq!(state.current_scene(), Some("empty.json"));
    assert_eq!(fs::read(root.0.join("showcase.json")).unwrap(), before);
}

#[test]
fn leave_session_save_as_respects_input_ownership_and_preserves_the_project_draft() {
    use crate::workspace_input::save_as;
    use xgc_ui::input::Keyboard;
    let (root, mut state) = draft();
    let scene = root.0.join("showcase.json");
    let before = fs::read(&scene).unwrap();
    let selection = state.selected();
    let draft = state.world().world_data();
    for ownership in [
        Keyboard {
            game: true,
            ..Default::default()
        },
        Keyboard {
            interrupted: true,
            ..Default::default()
        },
        Keyboard {
            overlay: true,
            ..Default::default()
        },
        Keyboard {
            pointer_busy: true,
            ..Default::default()
        },
        Keyboard {
            text: true,
            ..Default::default()
        },
    ] {
        assert!(save_as(ownership, &mut state).unwrap().is_none());
        assert!(state.project_copy().is_none());
    }
    let Some(Outcome::ProjectCopy(form)) = save_as(Keyboard::default(), &mut state).unwrap() else {
        panic!("Expected Save Project As")
    };
    form.escape(&mut state).unwrap();
    assert_eq!(state.world().world_data(), draft);
    assert_eq!(state.selected(), selection);
    assert_eq!(state.current_scene(), Some("showcase.json"));
    assert!(state.is_dirty() && state.can_undo());
    assert_eq!(fs::read(scene).unwrap(), before);
    let mut standalone = EditorState::demo();
    let Some(Outcome::File(page)) = save_as(Keyboard::default(), &mut standalone).unwrap() else {
        panic!("Expected Save Scene As")
    };
    assert!(matches!(page.destination(), Destination::Stay));
    page.cancel(&mut standalone).unwrap();
}

#[cfg(windows)]
#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，验证原生工程切场审核只读且不丢草稿"]
fn leave_session_xgame_rechecks_original_and_target_without_touching_the_source() {
    use crate::play::native_tests::{assert_project_unchanged, env_path, project_files};
    let root = env_path("XGC_SAVE_PROJECT");
    let files = project_files(&root);
    let id = EntityId::from_raw(25);
    let mut state = EditorState::load(&root, false).unwrap();
    state.select(Some(id));
    state.set_entity_position(id, [0., 0., 1.5]).unwrap();
    let world = state.world().world_data();
    let next = "scenes/character.json";
    assert!(state.scenes().any(|s| s == next));
    let mut review = Review::new(Destination::Scene(next.into(), None), &mut state);
    assert_eq!(state.project_location().unwrap().kind(), "Source project");
    assert_eq!(state.current_scene(), Some("scenes/showcase.json"));
    assert!(matches!(review.destination(),Destination::Scene(target,None) if target==next));
    let summary = &review.summary;
    assert!(summary.available && !summary.environment);
    assert_eq!((summary.added, summary.changed, summary.removed), (0, 1, 0));
    assert!(review.current(&state));
    assert!(matches!(
        review.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(review.decide(&mut state, Choice::Discard).is_err());
    assert_eq!(state.selected(), Some(id));
    assert_eq!(state.world().world_data(), world);
    assert!(state.is_dirty() && state.can_undo());
    assert_project_unchanged(&root, &files);
    assert!(state.undo().unwrap());
    state.open_scene(next).unwrap();
    assert_eq!(state.current_scene(), Some(next));
    assert_project_unchanged(&root, &files);
    eprintln!("XGame scenes/showcase.json -> {next} added=0 changed=1 removed=0 selected=25 cancel=preserved");
}
