//! 创建表单从预览到切换只接受同一次审核，失败不写入原工程或新目录。
use super::*;

#[test]
fn creation_session_editing_away_and_back_rejects_the_earlier_press() {
    let tmp = Scratch::new();
    let target = tmp.0.join("游戏");
    let mut form = form(&target);
    let first = form.press().unwrap();
    form.set_name("其他".into());
    form.set_name("游戏".into());
    form.refresh();
    assert!(
        form.submit(first).is_none(),
        "Restoring the text revived a retired press"
    );
    assert!(!target.exists());
}

#[test]
fn creation_session_failed_recheck_requires_a_new_confirmation() {
    let tmp = Scratch::new();
    let target = tmp.0.join("游戏");
    fs::create_dir(&target).unwrap();
    let mut form = form(&target);
    let first = form.press().unwrap();
    let file = target.join("保留.txt");
    fs::write(&file, "author").unwrap();
    form.refresh();
    assert!(form.press().is_none());
    fs::rename(file, tmp.0.join("original.txt")).unwrap();
    assert!(
        form.submit(first).is_none(),
        "A failed recheck left a pending confirmation active"
    );
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
}

#[test]
fn creation_session_changing_a_submitted_target_cannot_save_a_draft_or_create_the_old_project() {
    let (source, mut state) = draft();
    let original = fs::read(source.0.join("showcase.json")).unwrap();
    let before = state.world().world_data();
    let tmp = Scratch::new();
    let target = tmp.0.join("Old");
    let other = tmp.0.join("New");
    let mut form = form(&target);
    let request = form.submit(form.press().unwrap()).unwrap();
    let mut review = Review::new(Destination::Switch(request), &mut state);
    form.drop_path(&other);
    form.refresh();
    assert!(!review.current(&state));
    assert!(
        review.decide(&mut state, Choice::Save).is_err(),
        "A superseded form created its former project"
    );
    assert!(!target.exists() && !other.exists());
    assert_eq!(state.world().world_data(), before);
    assert!(state.is_dirty() && state.can_undo());
    assert_eq!(fs::read(source.0.join("showcase.json")).unwrap(), original);
}

#[test]
fn creation_session_completed_request_cannot_create_a_second_game_at_the_same_path() {
    let tmp = Scratch::new();
    let target = tmp.0.join("Game");
    let mut form = form(&target);
    let request = form.submit(form.press().unwrap()).unwrap();
    let mut state = EditorState::default();
    request.open_clean(&mut state).unwrap();
    let moved = tmp.0.join("moved");
    fs::rename(&target, &moved).unwrap();
    let before = fs::read(moved.join("project.xgc")).unwrap();
    assert!(
        request.open_clean(&mut state).is_err(),
        "Replaying Create issued another game ID"
    );
    assert!(!target.exists());
    assert_eq!(fs::read(moved.join("project.xgc")).unwrap(), before);
}

#[test]
fn creation_session_occupied_before_press_or_during_review_saves_only_after_rechecking() {
    for late in [false, true] {
        let (source, mut state) = draft();
        let scene = source.0.join("showcase.json");
        let original = fs::read(&scene).unwrap();
        let world = state.world().world_data();
        let tmp = Scratch::new();
        let target = tmp.0.join("独立 工程");
        fs::create_dir(&target).unwrap();
        let marker = target.join("用户.txt");
        if !late {
            fs::write(&marker, "保留").unwrap();
        }
        let mut form = form(&target);
        if late {
            let request = form.submit(form.press().unwrap()).unwrap();
            let mut review = Review::new(Destination::Switch(request), &mut state);
            fs::write(&marker, "保留").unwrap();
            assert!(review.decide(&mut state, Choice::Save).is_err());
            assert!(matches!(
                review.decide(&mut state, Choice::Cancel),
                Ok(Outcome::Cancel)
            ));
        } else {
            assert!(form.press().is_none() && form.preview().unwrap().is_err());
        }
        assert!(state.is_dirty() && state.can_undo());
        assert_eq!(state.world().world_data(), world);
        assert_eq!(fs::read(&scene).unwrap(), original);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
        let saved = tmp.0.join("保留.txt");
        fs::rename(&marker, &saved).unwrap();
        form.refresh();
        let request = form.submit(form.press().unwrap()).unwrap();
        let mut review = Review::new(Destination::Switch(request), &mut state);
        assert!(matches!(
            review.decide(&mut state, Choice::Save),
            Ok(Outcome::Done)
        ));
        assert_eq!(state.project_name(), Some("独立 工程"));
        assert_eq!(fs::read_to_string(saved).unwrap(), "保留");
        assert_eq!(
            EditorState::open(&source.0).unwrap().world().world_data(),
            world
        );
    }
}

#[test]
fn creation_session_invalid_inputs_stay_editable_without_redirecting_the_destination() {
    let tmp = Scratch::new();
    let mut form = form(Path::new("Relative"));
    assert!(matches!(
        form.preview(),
        Some(Err("Enter an absolute path or choose Browse."))
    ));
    form.drop_path(&tmp.0.join("missing/target"));
    form.refresh();
    assert!(form.preview().unwrap().is_err() && form.press().is_none());
    let target = tmp.0.join("Game");
    form.drop_path(&target);
    form.set_first("../outside".into());
    form.refresh();
    assert!(form.preview().unwrap().is_err() && form.press().is_none());
    assert_eq!(form.first(), "../outside");
    form.set_first("  第一关  ".into());
    for name in ["folder/Game", r"..\Game"] {
        form.set_name(name.into());
        form.refresh();
        assert_eq!(form.name(), name);
        assert!(matches!(
            form.preview(),
            Some(Err("Use a single folder name."))
        ));
        assert!(form.press().is_none());
        form.hide();
        form.mode(true, None);
        form.mode(false, None);
        assert_eq!(form.name(), name);
    }
    form.set_name("New".into());
    form.refresh();
    let expected = form.preview().unwrap().unwrap();
    assert_eq!(expected.scene(), "scenes/第一关.json");
    assert_eq!(expected.path(), tmp.0.canonicalize().unwrap().join("New"));
    assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 0);
    let mut state = EditorState::default();
    form.submit(form.press().unwrap())
        .unwrap()
        .open_clean(&mut state)
        .unwrap();
    assert_eq!(state.current_scene(), Some("scenes/第一关.json"));
    assert!(tmp.0.join("New/scenes/第一关.json").is_file());
    assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
}

#[test]
fn creation_session_browser_never_accepts_an_old_folder_or_an_old_press() {
    let tmp = Scratch::new();
    let parent = tmp.0.join("空白 目录");
    fs::create_dir(&parent).unwrap();
    let target = parent.join("跨语言 日本語");
    let mut form = form(&target);
    let old = form.press().unwrap();
    form.browse();
    form.read_folder(tmp.0.join("missing"));
    form.refresh();
    assert!(form.new_here().is_err() && form.use_folder().is_err());
    assert!(form.press().is_none());
    form.cancel_browse();
    form.refresh();
    assert!(form.submit(old).is_none());
    assert_eq!(form.name(), "跨语言 日本語");
    form.browse();
    form.read_folder(parent.clone());
    form.new_here().unwrap();
    assert_eq!(form.name(), "");
    assert!(matches!(
        form.preview(),
        Some(Err("Enter the project name."))
    ));
    form.set_name("跨语言 日本語".into());
    form.refresh();
    let old = form.press().unwrap();
    form.hide();
    assert!(form.press().is_none());
    form.refresh();
    assert!(form.submit(old).is_none());
    let checked = form.preview().unwrap().unwrap();
    assert_eq!(
        checked.path(),
        parent.canonicalize().unwrap().join("跨语言 日本語")
    );
    assert_eq!(checked.scene(), "scenes/Main.json");
    assert!(!target.exists());
    let mut state = EditorState::default();
    form.submit(form.press().unwrap())
        .unwrap()
        .open_clean(&mut state)
        .unwrap();
    assert_eq!(state.project_name(), Some("跨语言 日本語"));
    let reopened = EditorState::open(&target).unwrap();
    assert_eq!(reopened.current_scene(), Some("scenes/Main.json"));
}

#[test]
fn creation_session_template_scene_and_manifest_switches_retire_previous_presses() {
    let tmp = Scratch::new();
    let existing = tmp.0.join("Existing");
    create(&existing, Template::Empty);
    let target = tmp.0.join("New");
    let mut form = form(&target);
    let old = form.press().unwrap();
    form.set_template(Template::Demo);
    form.set_template(Template::Empty);
    form.refresh();
    assert!(form.submit(old).is_none());
    let old = form.press().unwrap();
    form.set_first("Menu".into());
    form.set_first(String::new());
    form.refresh();
    assert!(form.submit(old).is_none());
    let old = form.press().unwrap();
    form.drop_path(&existing.join("project.xgc"));
    form.refresh();
    assert!(form.opening() && form.preview().unwrap().unwrap().identity().is_some());
    let old_open = form.press().unwrap();
    form.mode(false, None);
    form.refresh();
    assert_eq!(form.name(), "New");
    assert!(form.submit(old_open).is_none() && form.submit(old).is_none());
    let press = form.press().unwrap();
    let request = form.submit(press.clone()).unwrap();
    assert!(form.submit(press).is_none() && form.press().is_none());
    assert!(request.current() && !target.exists());
    form.set_template(Template::Collect);
    assert!(!request.current());
    form.refresh();
    let mut state = EditorState::default();
    form.submit(form.press().unwrap())
        .unwrap()
        .open_clean(&mut state)
        .unwrap();
    assert!(state.entities().iter().any(|e| e.name == "Star.2"));
    assert!(target.join("Scripts/Collect.lua").is_file());
}

#[test]
fn creation_session_editing_the_scene_keeps_form_input_and_cancel_keeps_the_draft() {
    let tmp = Scratch::new();
    let target = tmp.0.join("New");
    let mut form = form(&target);
    let mut state = EditorState::demo();
    let selected = state.spawn_entity("保留").unwrap();
    let before = state.world().world_data();
    let request = form.submit(form.press().unwrap()).unwrap();
    assert!(request.open_clean(&mut state).is_err());
    let mut review = Review::new(Destination::Switch(request), &mut state);
    assert!(matches!(
        review.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(review.decide(&mut state, Choice::Discard).is_err());
    form.refresh();
    assert_eq!(form.name(), "New");
    assert!(form.press().is_some() && !target.exists());
    assert!(state.is_dirty() && state.can_undo());
    assert_eq!(state.selected(), Some(selected));
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn creation_session_hidden_form_invalidates_even_a_deferred_first_save() {
    let tmp = Scratch::new();
    let target = tmp.0.join("New");
    let file = tmp.0.join("first.json");
    let mut form = form(&target);
    let mut state = EditorState::demo();
    state.spawn_entity("草稿").unwrap();
    let before = state.world().world_data();
    let request = form.submit(form.press().unwrap()).unwrap();
    let mut review = Review::new(Destination::Switch(request), &mut state);
    let page = first_file(&mut state, &mut review)
        .set_path(&mut state, file.clone())
        .unwrap();
    form.hide();
    form.refresh();
    assert!(page.save(&mut state).is_err());
    assert!(!target.exists() && !file.exists());
    assert_eq!(state.world().world_data(), before);
    assert!(state.is_dirty() && state.can_undo());
    page.cancel(&mut state).unwrap();
}

#[test]
fn creation_session_release_rechecks_disk_even_if_the_path_text_is_unchanged() {
    let tmp = Scratch::new();
    let target = tmp.0.join("New");
    fs::create_dir(&target).unwrap();
    let mut form = form(&target);
    let old = form.press().unwrap();
    let marker = target.join("保留");
    fs::write(&marker, "original").unwrap();
    assert!(form.submit(old.clone()).is_none());
    assert!(form.preview().unwrap().is_err() && form.press().is_none());
    fs::rename(&marker, tmp.0.join("original")).unwrap();
    form.refresh();
    assert!(form.submit(old).is_none());
    create(&target, Template::Empty);
    form.drop_path(&target.join("project.xgc"));
    form.refresh();
    let open = form.press().unwrap();
    fs::rename(&target, tmp.0.join("Old")).unwrap();
    create(&target, Template::Demo);
    assert!(form.submit(open).is_none());
    assert!(matches!(
        form.preview(),
        Some(Err(
            "Project changed. Review the destination and try again."
        ))
    ));
    form.browse();
    form.read_folder(target.clone());
    assert!(form.new_here().is_err());
    form.use_folder().unwrap();
    let mut state = EditorState::default();
    form.submit(form.press().unwrap())
        .unwrap()
        .open_clean(&mut state)
        .unwrap();
    assert_eq!(
        state.world().world_data(),
        EditorState::demo().world().world_data()
    );
}

#[cfg(windows)]
#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，检查从原生工程浏览、纠错和切换时原件不变"]
fn creation_session_xgame_browse_correct_create_and_reopen_preserves_source() {
    use crate::play::native_tests::{assert_project_unchanged, env_path, project_files};
    let project = env_path("XGC_SAVE_PROJECT");
    let input = project_files(&project);
    let mut state = EditorState::load(&project, false).unwrap();
    let tmp = Scratch::new();
    let parent = tmp.0.join("制作 作品");
    fs::create_dir(&parent).unwrap();
    let author = parent.join("作者.txt");
    fs::write(&author, "保留").unwrap();
    let mut form = form(&parent);
    assert!(form.press().is_none() && form.preview().unwrap().is_err());
    form.browse();
    form.read_folder(tmp.0.clone());
    assert!(form.browser().unwrap().children.contains(&parent));
    form.read_folder(parent.clone());
    form.new_here().unwrap();
    form.set_name("银河 银河系".into());
    form.refresh();
    form.hide();
    form.refresh();
    let target = parent.join("银河 银河系");
    let preview = form.preview().unwrap().unwrap();
    assert_eq!(
        preview.path(),
        parent.canonicalize().unwrap().join("银河 银河系")
    );
    assert_eq!(preview.scene(), "scenes/Main.json");
    assert!(!target.exists());
    assert_project_unchanged(&project, &input);
    form.submit(form.press().unwrap())
        .unwrap()
        .open_clean(&mut state)
        .unwrap();
    assert_eq!(state.project_name(), Some("银河 银河系"));
    let reopened = EditorState::open(&target).unwrap();
    assert_eq!(reopened.current_scene(), Some("scenes/Main.json"));
    assert_eq!(fs::read_to_string(&author).unwrap(), "保留");
    assert_project_unchanged(&project, &input);
    eprintln!("XGame preserved; occupied parent -> new child -> reopened scenes/Main.json");
}
