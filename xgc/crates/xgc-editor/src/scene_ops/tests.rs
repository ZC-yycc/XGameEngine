//! 无需窗口检查编辑草稿、磁盘版本与离开意图，成功和失败都核对原件及历史。
use super::{
    draft::{Choice, Destination, FileRequest, Outcome, Review},
    project::{Action, Identity, ProjectRequest},
};
use crate::{fixtures::static_project, scratch::Scratch, EditorState};
use std::{fs, path::Path};
use xgc_base::EntityId;
use xgc_store::load_project;

fn first_file(state: &mut EditorState, review: &mut Review) -> FileRequest {
    let Outcome::File(page) = review.decide(state, Choice::Save).unwrap() else {
        panic!("Expected Save Scene As")
    };
    page
}

fn draft() -> (Scratch, EditorState) {
    let root = static_project();
    let mut state = EditorState::open(&root.0).unwrap();
    let id = EntityId::from_raw(22);
    state.select(Some(id));
    state.checkpoint();
    state.set_entity_position(id, [-7., 0.5, 0.]).unwrap();
    (root, state)
}

fn open(path: &Path) -> ProjectRequest {
    ProjectRequest {
        path: path.to_owned(),
        action: Action::Open {
            replaced: None,
            identity: Box::new(Identity::read(path).unwrap()),
        },
    }
}

#[test]
fn review_counts_authored_edits_and_saves_only_the_pre_play_world() {
    let (root, mut state) = draft();
    let scene = root.0.join("showcase.json");
    let bytes = fs::read(&scene).unwrap();
    state.select(Some(EntityId::from_raw(24)));
    state.delete_selected().unwrap();
    state.spawn_entity("草稿").unwrap();
    let edit = state.world().world_data();
    state.play(Default::default()).unwrap();
    state.pause();
    state.step().unwrap();
    let mut review = Review::new(Destination::Close, &mut state);
    let summary = &review.summary;
    assert!(summary.available && !summary.environment);
    assert_eq!((summary.added, summary.changed, summary.removed), (1, 1, 1));
    assert!(matches!(
        review.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(state.is_playing() && fs::read(&scene).unwrap() == bytes);
    let mut review = Review::new(Destination::Close, &mut state);
    state.step().unwrap();
    assert_ne!(state.world().world_data(), edit);
    assert!(matches!(
        review.decide(&mut state, Choice::Save),
        Ok(Outcome::Close)
    ));
    assert_eq!(xgc_store::load_world(&scene).unwrap(), edit);
    assert!(!state.is_playing() && !state.is_dirty());
}

#[test]
fn invalid_target_then_external_edit_preserve_history_until_retry() {
    let (root, mut state) = draft();
    let scene = root.0.join("showcase.json");
    let next = root.0.join("empty.json");
    let old = fs::read(&scene).unwrap();
    let good = fs::read(&next).unwrap();
    let world = state.world().world_data();
    let selected = state.selected();
    let mut review = Review::new(Destination::Scene("empty.json".into(), None), &mut state);
    fs::write(&next, b"broken").unwrap();
    for choice in [Choice::Save, Choice::Discard] {
        assert!(review.decide(&mut state, choice).is_err());
        assert!(fs::read(&scene).unwrap() == old && state.can_undo() && state.is_dirty());
        assert_eq!(state.selected(), selected);
    }
    fs::write(next, good).unwrap();
    fs::write(&scene, b"external").unwrap();
    assert!(review.decide(&mut state, Choice::Save).is_err());
    assert_eq!(state.world().world_data(), world);
    assert_eq!(fs::read(&scene).unwrap(), b"external");
    fs::write(&scene, old).unwrap();
    review.decide(&mut state, Choice::Save).unwrap();
    assert_eq!(xgc_store::load_world(&scene).unwrap(), world);
    assert_eq!(state.current_scene(), Some("empty.json"));
    assert!(!state.is_dirty() && !state.can_undo() && state.selected().is_none());
}

#[test]
fn same_scene_save_keeps_the_edited_world_and_history() {
    let (root, mut state) = draft();
    let world = state.world().world_data();
    let mut review = Review::new(Destination::Scene("showcase.json".into(), None), &mut state);
    review.decide(&mut state, Choice::Save).unwrap();
    assert_eq!(state.world().world_data(), world);
    assert!(!state.is_dirty() && state.undo().unwrap() && state.is_dirty());
    assert!(state.redo().unwrap() && !state.is_dirty());
    state.save().unwrap();
    assert_eq!(
        xgc_store::load_world(&root.0.join("showcase.json")).unwrap(),
        world
    );
}

#[test]
fn old_approval_cannot_follow_a_reopened_or_revised_document() {
    let (root, mut state) = draft();
    let file = root.0.join("showcase.json");
    let bytes = fs::read(&file).unwrap();
    for choice in [Choice::Save, Choice::Discard] {
        let mut review = Review::new(Destination::Scene("empty.json".into(), None), &mut state);
        assert!(state.undo().unwrap() && state.redo().unwrap());
        assert!(review.decide(&mut state, choice).is_err());
        let mut review = Review::new(Destination::Close, &mut state);
        state = EditorState::open(&root.0).unwrap();
        state.spawn_entity("新的编辑").unwrap();
        assert!(review.decide(&mut state, choice).is_err());
        assert!(state.is_dirty() && state.can_undo() && fs::read(&file).unwrap() == bytes);
    }
}

#[test]
fn first_save_rejects_occupied_files_and_never_reuses_an_exit_request() {
    let root = Scratch::new();
    let file = root.0.join("一次.json");
    let mut state = EditorState::demo();
    state.spawn_entity("原件").unwrap();
    let mut review = Review::new(Destination::Close, &mut state);
    let mut pending = first_file(&mut state, &mut review);
    for path in [Path::new("local.json"), &root.0.join("bad.txt")] {
        pending = pending.set_path(&mut state, path.to_owned()).unwrap();
        assert!(pending.save(&mut state).is_err());
    }
    fs::write(&file, b"occupied").unwrap();
    let pending = pending.set_path(&mut state, file.clone()).unwrap();
    assert!(pending.save(&mut state).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"occupied");
    let file = root.0.join("另存.json");
    state.spawn_entity("未复核").unwrap();
    let pending = pending.set_path(&mut state, file.clone()).unwrap();
    assert!(pending.save(&mut state).is_err() && !file.exists());
    let save = state.open_scene_file().unwrap();
    assert_eq!(save.path(&state).unwrap(), file);
    assert!(matches!(save.save(&mut state), Ok(Outcome::Done)));
    assert!(!state.is_dirty() && state.can_undo());
    state.spawn_entity("普通保存").unwrap();
    state.save().unwrap();
    assert_eq!(
        xgc_store::load_world(&file).unwrap(),
        state.world().world_data()
    );
}

#[test]
fn project_identity_is_revalidated_before_first_save() {
    let target = static_project();
    let root = Scratch::new();
    let file = root.0.join("独立场景.json");
    let mut state = EditorState::demo();
    state.spawn_entity("离开前").unwrap();
    let world = state.world().world_data();
    let request = open(&target.0);
    assert!(request.open_clean(&mut state).is_err());
    let mut review = Review::new(Destination::Switch(request), &mut state);
    let pending = first_file(&mut state, &mut review);
    let manifest = target.0.join("project.xgc");
    let bytes = fs::read(&manifest).unwrap();
    fs::write(&manifest, b"broken").unwrap();
    let pending = pending.set_path(&mut state, file.clone()).unwrap();
    assert!(pending.save(&mut state).is_err());
    assert!(!file.exists() && state.is_dirty() && state.can_undo());
    fs::write(&manifest, bytes).unwrap();
    assert!(matches!(pending.save(&mut state), Ok(Outcome::Done)));
    assert_eq!(xgc_store::load_world(&file).unwrap(), world);
    assert_eq!(state.current_scene(), Some("showcase.json"));
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn recovery_requires_consent_and_rechecks_disk_before_creating_a_copy() {
    let (root, mut state) = draft();
    let tmp = Scratch::new();
    let dest = tmp.0.join("恢复");
    let scene = root.0.join("showcase.json");
    let mut bytes = fs::read(&scene).unwrap();
    let world = state.world().world_data();
    let mut review = Review::new(Destination::Close, &mut state);
    bytes.push(b' ');
    fs::write(&scene, &bytes).unwrap();
    assert!(review.decide(&mut state, Choice::Save).is_err());
    let Outcome::ProjectCopy(page) = review.decide(&mut state, Choice::Copy).unwrap() else {
        panic!("Expected Save Project As")
    };
    let copy = page
        .set_destination(&mut state, dest.clone())
        .unwrap()
        .review(&mut state)
        .unwrap();
    assert!(
        copy.view(&state)
            .unwrap()
            .review()
            .unwrap()
            .plan()
            .scene_conflict()
            && !copy.can_save(&state)
    );
    let copy = copy.use_draft(&mut state, true).unwrap();
    *bytes.last_mut().unwrap() = b'\n';
    fs::write(&scene, &bytes).unwrap();
    assert!(copy.commit(&mut state).is_err() && !dest.exists());
    let next = state.review_project_copy(&dest).unwrap();
    let next = next.use_draft(&mut state, true).unwrap();
    next.commit(&mut state).unwrap();
    assert!(fs::read(scene).unwrap() == bytes);
    assert_eq!(state.world().world_data(), world);
    assert_eq!(
        xgc_store::load_world(&dest.join("showcase.json")).unwrap(),
        world
    );
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn inventory_matches_exact_saved_bytes_and_excludes_user_data() {
    use xgc_store::project::CopyKind;
    let source = static_project();
    let tmp = Scratch::new();
    let dest = tmp.0.join("副本");
    let mut state = EditorState::open(&source.0).unwrap();
    state.spawn_entity("草稿").unwrap();
    for path in [
        "Resources/notes.txt",
        "Saves/slot.bin",
        "target/release.txt",
        ".git/HEAD",
        "notes.txt",
    ] {
        let file = source.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "author").unwrap();
    }
    let review = state.review_project_copy(&dest).unwrap();
    use super::copy::Filter;
    let copy = review.view(&state).unwrap().review().unwrap();
    let plan = copy.plan();
    assert!(copy.entries(Filter::All).eq(plan.entries()));
    for (filter, skipped) in [(Filter::Included, false), (Filter::Skipped, true)] {
        assert!(copy.entries(filter).eq(plan
            .entries()
            .filter(|(_, kind, _)| (*kind == CopyKind::Skip) == skipped)));
    }
    assert!(!dest.exists());
    assert_ne!(
        plan.game_id(),
        &load_project(&source.0.join("project.xgc")).unwrap().game_id
    );
    assert_eq!(
        plan.entries()
            .filter(|(_, kind, _)| *kind == CopyKind::Draft)
            .count(),
        1
    );
    for skipped in ["Saves", "target", ".git", "notes.txt"] {
        assert!(plan
            .entries()
            .any(|(p, kind, _)| p == Path::new(skipped) && kind == CopyKind::Skip));
    }
    let plan = review.commit(&mut state).unwrap();
    let mut sum = 0;
    for (path, kind, bytes) in plan.entries() {
        let file = dest.join(path);
        match kind {
            CopyKind::Skip => assert!(!file.exists()),
            CopyKind::Folder => assert!(file.is_dir()),
            _ => {
                assert_eq!(fs::metadata(&file).unwrap().len(), bytes, "{file:?}");
                sum += bytes;
            }
        }
    }
    assert_eq!(sum, plan.bytes());
    assert_eq!(
        fs::read(dest.join("Resources/notes.txt")).unwrap(),
        b"author"
    );
    assert_eq!(
        plan.game_id(),
        &load_project(&dest.join("project.xgc")).unwrap().game_id
    );
}

#[test]
fn draft_guard_copy_cannot_implicitly_accept_a_conflicting_draft() {
    let source = static_project();
    let tmp = Scratch::new();
    let dest = tmp.0.join("副本");
    let mut state = EditorState::open(&source.0).unwrap();
    state.spawn_entity("未提交").unwrap();
    let scene = source.0.join("showcase.json");
    let mut external = fs::read(&scene).unwrap();
    external.push(b' ');
    fs::write(&scene, &external).unwrap();
    let plan = state.review_project_copy(&dest).unwrap();
    assert!(plan
        .view(&state)
        .unwrap()
        .review()
        .unwrap()
        .plan()
        .scene_conflict());
    assert!(
        plan.commit(&mut state).is_err(),
        "未确认使用草稿就覆盖了副本中的外部改动"
    );
    assert!(!dest.exists() && state.is_dirty() && state.can_undo());
    assert!(fs::read(scene).unwrap() == external);
}

mod copy;
mod leave;
mod projects;
mod views;

#[test]
fn external_guard_save_checks_the_game_before_touching_identical_bytes() {
    let (root, mut state) = draft();
    let file = root.0.join("showcase.json");
    let bytes = fs::read(&file).unwrap();
    let before = state.world().world_data();
    crate::fixtures::replace_game(&root.0);
    assert!(
        state.save().is_err(),
        "同路径换了游戏，编辑器仍覆盖它的场景"
    );
    assert!(fs::read(&file).unwrap() == bytes);
    assert!(state.is_dirty() && state.can_undo() && state.world().world_data() == before);
}

#[test]
fn external_guard_scene_key_cannot_be_reassigned_before_save() {
    let (root, mut state) = draft();
    let file = root.0.join("project.xgc");
    let mut manifest = load_project(&file).unwrap();
    let list = &mut manifest.scene_catalog;
    let entry = list.entry_scene.clone();
    let other = list
        .files
        .iter()
        .find(|f| f.scene != entry)
        .unwrap()
        .scene
        .clone();
    for row in &mut list.files {
        if row.scene == entry {
            row.scene = other.clone()
        } else if row.scene == other {
            row.scene = entry.clone()
        }
    }
    xgc_store::save_project(&file, &manifest).unwrap();
    let path = root.0.join("showcase.json");
    let saved = fs::read(&path).unwrap();
    assert!(
        state.save().is_err(),
        "同一个世界已经改挂到另一个场景，仍接受旧保存"
    );
    assert!(state.is_dirty() && state.can_undo() && fs::read(path).unwrap() == saved);
}

#[test]
fn external_guard_switch_keeps_the_draft_when_the_project_was_replaced() {
    let (root, mut state) = draft();
    let before = state.world().world_data();
    let mut review = Review::new(Destination::Scene("empty.json".into(), None), &mut state);
    crate::fixtures::replace_game(&root.0);
    assert!(
        review.decide(&mut state, Choice::Discard).is_err(),
        "旧工程的放弃决定切到了另一个游戏"
    );
    assert!(state.is_dirty() && state.can_undo() && state.world().world_data() == before);
}

#[test]
fn external_guard_play_refuses_a_new_game_under_the_old_session() {
    let (root, mut state) = draft();
    crate::fixtures::replace_game(&root.0);
    assert!(
        state.play(Default::default()).is_err(),
        "替换工程后沿用原游戏的试玩数据范围"
    );
    assert!(!state.is_playing() && state.can_undo());
}

#[test]
fn external_guard_switch_uses_registered_world_names_and_preserves_path_errors() {
    let (dir, mut state) = draft();
    state
        .replace_scene("./showcase.json", super::LeaveScene::Save, None)
        .unwrap();
    assert_eq!(state.current_scene(), Some("showcase.json"));
    assert!(!state.is_dirty() && state.can_undo());
    let saved = fs::read(dir.0.join("showcase.json")).unwrap();
    let err = state.open_scene("../unregistered.json").unwrap_err();
    assert!(err.contains("场景路径不合法"), "{err}");
    assert!(state.can_undo() && saved == fs::read(dir.0.join("showcase.json")).unwrap());
    state.open_scene(r".\empty.json").unwrap();
    assert_eq!(state.current_scene(), Some("empty.json"));
    state.save().unwrap();
}

#[test]
fn inspection_does_not_create_a_project_lock() {
    let project = static_project();
    let lock = project.0.join(".xgc-project.lock");
    if lock.exists() {
        fs::remove_file(&lock).unwrap();
    }
    for path in [project.0.clone(), project.0.join("showcase.json")] {
        crate::headless_check(Some(path)).unwrap();
        assert!(!lock.exists(), "只读检查不应取得作者锁");
    }
}

#[test]
fn projects_opened_on_one_clock_tick_do_not_mix_assets() {
    let now = std::time::SystemTime::now();
    let first = Scratch::at(now);
    fs::create_dir(first.0.join("Assets")).unwrap();
    fs::write(first.0.join("Assets/private.lua"), "local a = 1").unwrap();
    let second = Scratch::at(now);
    assert!(!second.0.join("Assets/private.lua").exists());
    drop(second);
    assert!(first.0.join("Assets/private.lua").is_file());
}
