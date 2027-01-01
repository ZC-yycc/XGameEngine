//! 草稿可以随面板隐藏，场景、历史和工程文件只能看到已确认的名称。
use super::*;
use crate::{
    fixtures::prefabs::{project, ASSET, MANIFEST, META, OTHER, SCENE},
    scene_ops::{
        draft::{Choice, Destination, Outcome, Review},
        project::{Action, Identity, ProjectRequest},
    },
    scratch::Scratch,
};

fn pending(state: &mut EditorState, object: EntityId) -> Rename {
    let draft = Rename::begin(state, object).unwrap();
    draft.edit(state, "未提交の塔").unwrap();
    draft
}

#[test]
fn undo_cannot_remove_the_object_being_named() {
    let mut state = EditorState::default();
    let new = state.spawn_entity("New").unwrap();
    let draft = pending(&mut state, new);
    assert!(state.undo().is_err(), "撤销删掉了改名目标");
    assert_eq!(name(&state, new), Some("New"));
    assert!(state.can_undo() && !state.can_redo());
    draft.edit(&mut state, "Object").unwrap();
    draft.edit(&mut state, "Object 42").unwrap();
    draft.apply(&mut state).unwrap();
    assert_eq!(name(&state, new), Some("Object 42"));
    assert!(state.undo().unwrap());
    assert_eq!(name(&state, new), Some("New"));
    assert!(state.undo().unwrap());
    assert!(state.world().key(new).is_none() && !state.can_undo());
}

#[test]
fn hidden_name_stops_play_before_creating_a_session() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let _draft = pending(&mut state, id(13));
    state.search_objects("Pillar");
    assert!(
        state.play(Default::default()).is_err(),
        "隐藏改名时启动了试玩"
    );
    assert!(!state.is_playing() && !state.is_dirty());
}

#[test]
fn clean_scene_cannot_drop_a_filtered_name() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let _draft = pending(&mut state, id(13));
    state.search_objects("Pillar");
    assert!(state.open_scene(OTHER).is_err(), "场景替换使草稿失效");
    assert_eq!(state.current_scene(), Some(SCENE));
}

#[test]
fn clean_project_cannot_replace_the_draft_owner() {
    let dir = static_project();
    let other = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let request = ProjectRequest {
        path: other.0.join(MANIFEST),
        action: Action::Open {
            replaced: None,
            identity: Box::new(Identity::read(&other.0).unwrap()),
        },
    };
    let _draft = pending(&mut state, id(13));
    assert!(
        request.open_clean(&mut state).is_err(),
        "另一工程替换了有输入的会话"
    );
    assert_eq!(
        state.path().unwrap().canonicalize().unwrap(),
        dir.0.join(SCENE).canonicalize().unwrap()
    );
}

#[test]
fn previous_close_approval_cannot_discard_or_save_a_new_name() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let new = state.spawn_entity("Unsaved").unwrap();
    let mut close = Review::new(Destination::Close, &mut state);
    let _draft = pending(&mut state, new);
    for choice in [Choice::Discard, Choice::Save, Choice::Copy] {
        assert!(
            close.decide(&mut state, choice).is_err(),
            "已有退出确认越过了改名"
        );
    }
    assert!(matches!(
        close.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(state.is_dirty());
}

#[test]
fn saving_an_earlier_edit_cannot_skip_the_name() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let new = state.spawn_entity("Unsaved").unwrap();
    let bytes = fs::read(dir.0.join(SCENE)).unwrap();
    let _draft = pending(&mut state, new);
    assert!(state.save().is_err(), "未确认名称时保存了旧内容");
    assert!(state.is_dirty());
    assert_eq!(fs::read(dir.0.join(SCENE)).unwrap(), bytes);
}

#[test]
fn save_as_cannot_detach_the_scene_being_named() {
    let dir = static_project();
    let other = Scratch::new();
    let path = other.0.join("detached.json");
    let mut state = EditorState::open(&dir.0).unwrap();
    let _draft = pending(&mut state, id(13));
    assert!(state.save_as(&path).is_err(), "另存场景遗漏了输入");
    assert!(!path.exists());
    assert_eq!(state.current_scene(), Some(SCENE));
}

#[test]
fn reviewed_project_copy_cannot_switch_sessions_after_typing() {
    let dir = static_project();
    let other = Scratch::new();
    let path = other.0.join("copy");
    let mut state = EditorState::open(&dir.0).unwrap();
    let preview = state.review_project_copy(&path).unwrap();
    let _draft = pending(&mut state, id(13));
    assert!(
        state.accept_project_copy(&preview).is_err(),
        "旧工程预览创建了副本"
    );
    assert!(state.save_project_as(&path).is_err());
    assert!(!path.exists());
}

#[test]
fn prefab_review_cannot_publish_a_partially_edited_name() {
    let (dir, mut state) = project();
    state
        .edit_field(
            id(23),
            Name::ID.0,
            "value",
            Value::String("Intermediate".into()),
        )
        .unwrap();
    let review = state.preview_prefab().unwrap();
    assert!(!review.view(&state).unwrap().plan().changes().is_empty());
    let files = || [ASSET, META, MANIFEST, SCENE, OTHER].map(|p| fs::read(dir.0.join(p)).unwrap());
    let before = files();
    let draft = pending(&mut state, id(23));
    assert!(
        review.commit(&mut state).is_err(),
        "旧写回预览发布了中间名称"
    );
    assert!(state.preview_prefab().is_err());
    assert!(state.apply_selected_prefab().is_err());
    assert_eq!(files(), before);
    assert!(state.is_dirty());
    draft.apply(&mut state).unwrap();
    let accepted = state.preview_prefab().unwrap();
    // 写回成员名称只修改来源。场景须另外保存，不能顺便提交作者的其他编辑。
    assert_eq!(
        accepted.view(&state).unwrap().plan().scene_writes().count(),
        0
    );
    assert_eq!(accepted.commit(&mut state).unwrap(), 3);
    let after = files();
    assert!(after[1..] == before[1..]);
    let asset = std::str::from_utf8(&after[0]).unwrap();
    assert!(asset.contains("未提交の塔") && !asset.contains("Intermediate"));
    assert!(state.is_dirty());
    state.save().unwrap();
    let reopened = EditorState::open(&dir.0).unwrap();
    assert_eq!(name(&reopened, id(23)), Some("未提交の塔"));
    assert_eq!(files()[0], after[0]);
    assert!(!state.is_dirty());
}

#[test]
fn delete_review_and_new_objects_cannot_supersede_the_name() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    state.select(Some(id(13)));
    let remove = state.request_removal().unwrap().unwrap();
    let manifest = fs::read(dir.0.join(MANIFEST)).unwrap();
    let _draft = pending(&mut state, id(14));
    assert!(
        state.apply_removal(&remove).is_err(),
        "确认删除了含改名对象的父级"
    );
    assert!(state.spawn_entity("Other").is_err());
    assert_eq!(fs::read(dir.0.join(MANIFEST)).unwrap(), manifest);
    assert!(!state.is_dirty());
}

#[test]
fn cancelled_name_cannot_capture_a_retry_on_the_same_row() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let old = pending(&mut state, id(22));
    assert!(Rename::begin(&mut state, id(13)).is_err());
    old.cancel(&mut state).unwrap();
    let retry = Rename::begin(&mut state, id(22)).unwrap();
    retry.edit(&mut state, "新草稿").unwrap();
    assert!(old.edit(&mut state, "Late").is_err());
    assert!(old.apply(&mut state).is_err());
    assert!(old.reveal(&mut state).is_err());
    assert!(old.cancel(&mut state).is_err());
    assert_eq!(state.pending_rename().unwrap().1, "新草稿");
    assert!(!state.is_dirty() && !state.can_undo());
    retry.apply(&mut state).unwrap();
    assert_eq!(name(&state, id(22)), Some("新草稿"));
    assert!(state.pending_rename().is_none());
}

#[test]
fn reveal_reaches_the_original_child_after_folding_and_filtering() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    state.select(Some(id(13)));
    let view = state.scene_view().unwrap();
    view.set_hierarchy_window(0, 1);
    drop(pending(&mut state, id(23)));
    state.scene_view().unwrap().fold(id(22));
    state.search_objects("#13");
    assert!(state
        .scene_view()
        .unwrap()
        .outline()
        .index(id(23))
        .is_none());
    let (owner, text) = state.pending_rename().unwrap();
    assert_eq!(owner.id(), id(23));
    assert_eq!(text, "未提交の塔");
    let owner = owner.clone();
    owner.reveal(&mut state).unwrap();
    let view = state.scene_view().unwrap();
    assert_eq!(view.object_query(), "");
    assert_eq!(view.row(0).unwrap().id, id(23));
    assert!(!view.outline().collapsed(id(22)));
    state.select(Some(id(13)));
    owner.apply(&mut state).unwrap();
    assert_eq!(name(&state, id(23)), Some("未提交の塔"));
    assert_eq!(name(&state, id(13)), Some("Platform"));
    assert_eq!(state.selected(), Some(id(13)));
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn last_text_wins_once_and_preserves_the_namesake_and_prefab_link() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let same = Rename::begin(&mut state, id(13)).unwrap();
    same.edit(&mut state, "Pillar").unwrap();
    same.apply(&mut state).unwrap();
    assert_eq!(name(&state, id(13)), name(&state, id(22)));
    let link = |s: &EditorState| {
        let w = s.world();
        w.get::<PrefabInstance>(w.key(id(22)).unwrap())
            .unwrap()
            .clone()
    };
    let original = link(&state);
    let draft = pending(&mut state, id(22));
    state.select(Some(id(13)));
    draft.edit(&mut state, "塔・탑").unwrap();
    draft.apply(&mut state).unwrap();
    assert!(draft.apply(&mut state).is_err());
    assert_eq!(state.selected(), Some(id(13)));
    assert!(state.undo().unwrap());
    assert_eq!(name(&state, id(13)), Some("Pillar"));
    assert_eq!(name(&state, id(22)), Some("Pillar"));
    assert!(state.redo().unwrap());
    state.save().unwrap();
    let mut reopened = EditorState::open(&dir.0).unwrap();
    assert_eq!(name(&reopened, id(13)), Some("Pillar"));
    assert_eq!(name(&reopened, id(22)), Some("塔・탑"));
    assert_eq!(link(&reopened), original);
    let bytes = fs::read(dir.0.join(SCENE)).unwrap();
    reopened.save().unwrap();
    assert_eq!(fs::read(dir.0.join(SCENE)).unwrap(), bytes);
}

#[test]
fn cancel_preserves_parent_navigation_and_the_pending_redo() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let object = state.spawn_entity("New").unwrap();
    assert!(state.undo().unwrap());
    state.select(Some(id(14)));
    state.scene_view().unwrap().field_query = "position".into();
    assert!(state.visit_parent());
    let draft = pending(&mut state, id(13));
    assert!(state.redo().is_err());
    draft.cancel(&mut state).unwrap();
    assert!(state.return_to_child(), "取消改名丢失了父级返回路径");
    assert_eq!(state.selected(), Some(id(14)));
    assert_eq!(state.scene_view().unwrap().field_query, "position");
    assert!(state.redo().unwrap());
    assert_eq!(name(&state, object), Some("New"));
}

#[test]
fn deleting_and_recreating_the_same_id_and_name_revokes_old_input() {
    let mut state = EditorState::default();
    let object = state.spawn_entity("New").unwrap();
    let draft = pending(&mut state, object);
    let w = state.world_mut().unwrap();
    let data = w.entity_data(object).unwrap();
    let key = w.key(object).unwrap();
    assert!(w.despawn(key));
    w.apply(&w.plan(vec![Command::Spawn { data }])).unwrap();
    assert_ne!(w.key(object).unwrap(), key);
    assert!(draft.reveal(&mut state).is_err());
    assert!(draft.apply(&mut state).is_err());
    assert_eq!(name(&state, object), Some("New"));
    draft.cancel(&mut state).unwrap();
}

#[test]
fn invalid_and_conflicting_names_survive_until_retry_or_explicit_cancel() {
    let mut state = EditorState::default();
    let target = state.spawn_entity("Old").unwrap();
    let draft = Rename::begin(&mut state, target).unwrap();
    draft.edit(&mut state, "a\tb").unwrap();
    assert!(draft.apply(&mut state).is_err());
    assert_eq!(state.pending_rename().unwrap().1, "a\tb");
    draft.edit(&mut state, "New").unwrap();
    state
        .edit_field(
            target,
            Name::ID.0,
            "value",
            Value::String("External".into()),
        )
        .unwrap();
    assert!(draft.apply(&mut state).is_err());
    assert_eq!(state.pending_rename().unwrap().1, "New");
    draft.cancel(&mut state).unwrap();
    let fresh = Rename::begin(&mut state, target).unwrap();
    assert_eq!(state.pending_rename().unwrap().1, "External");
    fresh.edit(&mut state, "New").unwrap();
    fresh.apply(&mut state).unwrap();
    assert!(state.undo().unwrap());
    assert_eq!(name(&state, target), Some("External"));
}

#[test]
fn cancelling_only_the_name_restores_a_clean_scene_without_writing() {
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let bytes = fs::read(dir.0.join(SCENE)).unwrap();
    state.select(Some(id(13)));
    let draft = pending(&mut state, id(13));
    state.search_objects("Pillar");
    let mut close = Review::new(Destination::Close, &mut state);
    assert!(!close.current(&state));
    assert!(matches!(
        close.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert_eq!(state.pending_rename().unwrap().1, "未提交の塔");
    draft.cancel(&mut state).unwrap();
    assert_eq!(state.scene_view().unwrap().object_query(), "Pillar");
    assert!(!state.is_dirty() && !state.can_undo());
    state.play(Default::default()).unwrap();
    state.stop();
    state.open_scene(OTHER).unwrap();
    assert_eq!(state.current_scene(), Some(OTHER));
    assert_eq!(fs::read(dir.0.join(SCENE)).unwrap(), bytes);
}

#[test]
fn previous_reviews_stop_offering_confirmation_during_rename() {
    let (dir, mut state) = project();
    let destination = Scratch::new();
    let copy = state
        .review_project_copy(&destination.0.join("copy"))
        .unwrap();
    let review = state.preview_prefab().unwrap();
    let remove = state.request_removal().unwrap().unwrap();
    assert!(
        copy.current(&state)
            && review.view(&state).unwrap().current(&state)
            && remove.current(&state)
    );
    let draft = pending(&mut state, id(23));
    assert!(!copy.current(&state), "副本预览仍可确认");
    assert!(
        !review.view(&state).unwrap().current(&state),
        "写回预览仍可确认"
    );
    assert!(!remove.current(&state), "删除预览仍可确认");
    assert!(!state.can_apply_prefab() && !state.can_revert_prefab());
    assert!(state.revert_selected_prefab().is_err());
    assert!(state
        .revert_prefab_field(id(23), Name::ID.0, "value")
        .is_err());
    assert!(state
        .reparent(&[id(13)], Some(id(22)), [1280, 720])
        .is_err());
    draft.cancel(&mut state).unwrap();
    assert!(state.can_apply_prefab() && state.can_revert_prefab());
    assert!(!state.is_dirty() && dir.0.join(ASSET).is_file());
}

#[cfg(windows)]
#[test]
fn a_clean_scene_cannot_start_an_export_with_pending_input() {
    use crate::build_ops::{Action, Export};
    let dir = static_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    let mut export = Export::open(&state).unwrap();
    let _draft = pending(&mut state, id(13));
    for action in [Action::Check, Action::Build] {
        let error = export
            .start(&state, action, Default::default(), None)
            .unwrap_err();
        assert_eq!(error, state.ensure_name_ready().unwrap_err());
        assert!(!export.running());
    }
}

#[test]
fn original_showcase_names_remain_isolated_through_undo() {
    let tmp = Scratch::new();
    let path = tmp.0.join(SCENE);
    fs::copy(crate::fixtures::showcase(), &path).unwrap();
    let original = fs::read(&path).unwrap();
    let mut state = EditorState::load(&path, false).unwrap();
    let before = state.world().world_data();
    let sibling = name(&state, id(21)).unwrap().to_owned();
    assert_eq!(name(&state, id(22)), Some(sibling.as_str()));
    let draft = Rename::begin(&mut state, id(22)).unwrap();
    draft.edit(&mut state, "塔・탑  Башня").unwrap();
    assert_eq!(state.world().world_data(), before);
    draft.apply(&mut state).unwrap();
    assert_eq!(name(&state, id(22)), Some("塔・탑  Башня"));
    assert_eq!(name(&state, id(21)), Some(sibling.as_str()));
    assert!(state.undo().unwrap() && !state.can_undo() && !state.is_dirty());
    assert_eq!(state.world().world_data(), before);
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn unicode_creation_and_case_insensitive_search_survive_a_save_as() {
    let mut state = EditorState::default();
    let mut draft = ObjectDraft::begin(&state);
    let text = "桥 일본어 Русский 日本語";
    draft.name = text.into();
    let object = draft.create_empty(&mut state).unwrap();
    assert_eq!(state.selected(), Some(object));
    let temp = Scratch::new();
    let file = temp.0.join("场景 テスト.json");
    state.save_as(&file).unwrap();
    let bytes = fs::read(&file).unwrap();
    let mut reopened = EditorState::open(&file).unwrap();
    assert_eq!(name(&reopened, object), Some(text));
    reopened.search_objects("русский");
    assert_eq!(reopened.accept_object_search(), Some(object));
    assert_eq!(reopened.selected(), Some(object));
    assert!(!reopened.is_dirty() && !reopened.can_undo());
    assert_eq!(fs::read(file).unwrap(), bytes);
}
