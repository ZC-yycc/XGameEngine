//! 资源草稿离开与创建回归只在当前分支的临时工程中执行。
use super::*;
use crate::{
    fixtures::SPINNER,
    resource_ops::selection::{Change, Picker, Target},
    scene_ops::draft::{Choice, Destination, Review},
    scratch::Scratch,
};

const BOX: &str = "Resources/Box.glb";
const ARCH: &str = "桥头 Kit";

fn picker(state: &mut EditorState, library: &Library, path: &str) -> Picker {
    let picker = Picker::model(state, library, Some(path)).unwrap();
    picker.edit_name(state, ARCH).unwrap();
    picker
}

fn fixture() -> (Scratch, EditorState, Library) {
    let dir = model_project();
    let mut state = EditorState::open(&dir.0).unwrap();
    state.select(Some(SPINNER));
    let library = Library::collect(&dir.0, &state.assets(), &[]);
    (dir, state, library)
}

#[test]
fn named_preview_survives_a_scene_switch_attempt() {
    let (_dir, mut state, library) = fixture();
    let _picker = picker(&mut state, &library, BOX);
    assert!(
        state.open_scene("empty.json").is_err(),
        "切场替换了输入中的草稿"
    );
    assert_eq!(state.current_scene(), Some("showcase.json"));
}

#[test]
fn clean_world_with_a_model_name_cannot_be_closed_by_an_old_review() {
    let (_dir, mut state, library) = fixture();
    let mut close = Review::new(Destination::Close, &mut state);
    let _picker = picker(&mut state, &library, BOX);
    assert!(!state.is_dirty());
    assert!(
        close.decide(&mut state, Choice::Discard).is_err(),
        "关闭确认忽略了模型名"
    );
}

#[test]
fn a_reviewed_copy_cannot_replace_a_named_preview() {
    let (_dir, mut state, library) = fixture();
    let other = Scratch::new();
    let destination = other.0.join("Copy");
    let approval = state.review_project_copy(&destination).unwrap();
    let _picker = picker(&mut state, &library, BOX);
    assert!(
        state.accept_project_copy(&approval).is_err(),
        "保存副本替换了输入中的草稿"
    );
    assert!(!destination.exists());
}

#[test]
fn start_play_does_not_discard_the_name() {
    let (_dir, mut state, library) = fixture();
    let _picker = picker(&mut state, &library, BOX);
    assert!(
        state.play(Default::default()).is_err(),
        "试玩切走了模型草稿"
    );
    assert!(!state.is_playing());
}

#[test]
fn preview_resolves_the_guid_to_the_indexed_model() {
    let (_dir, mut state, library) = fixture();
    let guid = library.reference(BOX).unwrap();
    assert!(guid.starts_with("guid://"));
    let picker = picker(&mut state, &library, guid);
    let picker = picker.selection(&state).unwrap();
    assert_eq!(picker.path(), Some(BOX));
    assert!(picker.ready(), "资源编号未打开模型预览");
}

#[test]
fn one_confirmation_can_only_claim_one_identity_even_after_undo() {
    let (dir, mut state, library) = fixture();
    let picker = picker(&mut state, &library, BOX);
    let before = state.world().world_data();
    let Change::Created(object) = picker.apply(&mut state, &library).unwrap() else {
        panic!()
    };
    assert_eq!(name(&state, object), Some(ARCH));
    let manifest = fs::read(dir.0.join("project.xgc")).unwrap();
    assert!(
        picker.apply(&mut state, &library).is_err(),
        "重复确认再次领取了实体编号"
    );
    assert!(state.undo().unwrap() && !state.can_undo());
    assert!(picker.apply(&mut state, &library).is_err());
    assert_eq!(fs::read(dir.0.join("project.xgc")).unwrap(), manifest);
    assert_eq!(state.world().world_data(), before);
    assert!(state.can_redo());
}

#[test]
fn confirmation_reveals_the_model_outside_the_old_object_search() {
    let (_dir, mut state, library) = fixture();
    state.search_objects(&format!("#{SPINNER}"));
    let picker = picker(&mut state, &library, BOX);
    let Change::Created(object) = picker.apply(&mut state, &library).unwrap() else {
        panic!()
    };
    let view = state.scene_view().unwrap();
    assert!(view.outline().index(object).is_some(), "原查询隐藏了新对象");
    assert!(view.object_query().is_empty());
    assert_eq!(state.selected(), Some(object));
    state.search_objects("");
    assert_eq!(state.selected(), Some(object));
}

#[test]
fn hidden_model_survives_replacement_close_and_scene_requests() {
    let (dir, mut state, library) = fixture();
    let files = state.assets();
    let before = state.world().world_data();
    let manifest = fs::read(dir.0.join("project.xgc")).unwrap();
    let draft = picker(&mut state, &library, BOX);
    draft.search(&mut state, " bOx ").unwrap();
    drop(draft);
    let material = Target::References(Binding::Material);
    assert!(Picker::open(&mut state, &library, &files, material, None).is_err());
    assert!(Picker::model(&mut state, &library, None).is_err());
    assert!(state.open_scene("empty.json").is_err());
    let mut close = Review::new(Destination::Close, &mut state);
    assert!(!close.current(&state));
    assert!(close.decide(&mut state, Choice::Discard).is_err());
    assert!(close.decide(&mut state, Choice::Cancel).is_ok());
    let selection = state.resource_selection().unwrap();
    assert_eq!(selection.model_input(), Some((ARCH, "Box")));
    assert_eq!(selection.query(), " bOx ");
    assert_eq!(selection.paths(&library), [BOX]);
    assert_eq!(selection.path(), Some(BOX));
    let restored = selection.picker();
    assert!(restored.close(&mut state).is_err());
    assert_eq!(state.world().world_data(), before);
    assert_eq!(fs::read(dir.0.join("project.xgc")).unwrap(), manifest);
    let Change::Created(object) = restored.apply(&mut state, &library).unwrap() else {
        panic!()
    };
    assert!(state.resource_selection().is_none());
    assert_eq!(name(&state, object), Some(ARCH));
    assert_eq!(
        Binding::Model.current(&state, object),
        library.reference(BOX).ok()
    );
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn changing_the_preview_keeps_the_authored_name_until_confirmed() {
    let (dir, mut state, library) = fixture();
    let manifest = fs::read(dir.0.join("project.xgc")).unwrap();
    let draft = picker(&mut state, &library, BOX);
    assert!(draft
        .choose(&mut state, &library, "Resources/bad.mat")
        .is_err());
    assert_eq!(draft.selection(&state).unwrap().path(), Some(BOX));
    draft
        .choose(&mut state, &library, "builtin://plane")
        .unwrap();
    let selection = draft.selection(&state).unwrap();
    assert_eq!(selection.model_input(), Some((ARCH, "plane")));
    assert!(selection.ready());
    assert!(!state.can_undo() && !state.is_dirty());
    assert_eq!(fs::read(dir.0.join("project.xgc")).unwrap(), manifest);
    let Change::Created(object) = draft.apply(&mut state, &library).unwrap() else {
        panic!()
    };
    assert_eq!(name(&state, object), Some(ARCH));
    assert_eq!(
        Binding::Model.current(&state, object),
        Some("builtin://plane")
    );
    state.save().unwrap();
    let reopened = EditorState::open(&dir.0).unwrap();
    assert_eq!(name(&reopened, object), Some(ARCH));
    assert_eq!(
        Binding::Model.current(&reopened, object),
        Some("builtin://plane")
    );
}

#[test]
fn cancellation_keeps_an_existing_redo_and_the_original_files() {
    let (dir, mut state, library) = fixture();
    let entity = state.spawn_entity("First").unwrap();
    state.undo().unwrap();
    let read = || ["project.xgc", "showcase.json", BOX].map(|f| fs::read(dir.0.join(f)).unwrap());
    let before = read();
    let world = state.world().world_data();
    let draft = picker(&mut state, &library, BOX);
    draft.edit_name(&mut state, "  ").unwrap();
    assert!(draft.close(&mut state).is_err());
    draft.cancel(&mut state).unwrap();
    assert!(state.resource_selection().is_none());
    assert_eq!(read(), before);
    assert_eq!(state.world().world_data(), world);
    assert!(state.redo().unwrap() && name(&state, entity) == Some("First"));
}

#[test]
fn default_preview_can_be_replaced_and_old_events_do_not_touch_its_successor() {
    let (_dir, mut state, library) = fixture();
    let old = Picker::model(&mut state, &library, None).unwrap();
    assert_eq!(
        old.selection(&state).unwrap().path(),
        Some("builtin://cube")
    );
    let active = picker(&mut state, &library, BOX);
    assert!(old.search(&mut state, "Fox").is_err());
    assert!(old.choose(&mut state, &library, "builtin://plane").is_err());
    assert!(old.refresh(&mut state, &library, &[]).is_err());
    assert!(old.edit_name(&mut state, "Late").is_err());
    assert!(old.cancel(&mut state).is_err());
    assert!(old.apply(&mut state, &library).is_err());
    let view = active.selection(&state).unwrap();
    assert_eq!(view.query(), "");
    assert_eq!(view.model_input(), Some((ARCH, "Box")));
    assert_eq!(view.path(), Some(BOX));
    assert!(!state.is_dirty() && !state.can_undo());
    active.edit_name(&mut state, "").unwrap();
    active.close(&mut state).unwrap();
    assert!(state.resource_selection().is_none());
}

#[test]
fn stale_preview_and_invalid_name_keep_the_complete_draft_until_retry() {
    let (dir, mut state, library) = fixture();
    let draft = picker(&mut state, &library, BOX);
    let file = dir.0.join(BOX);
    let original = fs::read(&file).unwrap();
    let manifest = fs::read(dir.0.join("project.xgc")).unwrap();
    fs::write(&file, b"invalid").unwrap();
    assert!(draft.apply(&mut state, &library).is_err());
    assert_eq!(
        state.resource_selection().unwrap().model_input(),
        Some((ARCH, "Box"))
    );
    draft.refresh(&mut state, &library, &[]).unwrap();
    assert!(!draft.selection(&state).unwrap().ready());
    fs::write(file, original).unwrap();
    assert!(draft.apply(&mut state, &library).is_err());
    draft.refresh(&mut state, &library, &[]).unwrap();
    draft.edit_name(&mut state, "x\ty").unwrap();
    assert!(draft.apply(&mut state, &library).is_err());
    assert_eq!(
        draft.selection(&state).unwrap().model_input(),
        Some(("x\ty", "Box"))
    );
    assert!(!state.can_undo());
    assert_eq!(fs::read(dir.0.join("project.xgc")).unwrap(), manifest);
    draft.edit_name(&mut state, ARCH).unwrap();
    draft.apply(&mut state, &library).unwrap();
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn old_picker_cannot_cross_worlds_or_return_after_play() {
    let (dir, mut state, library) = fixture();
    let draft = Picker::model(&mut state, &library, Some(BOX)).unwrap();
    let mut reopened = EditorState::open(&dir.0).unwrap();
    let other = picker(&mut reopened, &library, BOX);
    assert!(draft.cancel(&mut reopened).is_err());
    assert!(draft.apply(&mut reopened, &library).is_err());
    assert!(other.selection(&reopened).is_ok());
    state.play(Default::default()).unwrap();
    assert!(Picker::model(&mut state, &library, None).is_err());
    let files = state.assets();
    let inspect = Picker::open(
        &mut state,
        &library,
        &files,
        Target::References(Binding::Model),
        Some(BOX),
    )
    .unwrap();
    assert!(inspect.apply(&mut state, &library).is_err());
    state.stop();
    assert!(state.resource_selection().is_none());
    assert!(draft.apply(&mut state, &library).is_err());
    assert!(inspect.selection(&state).is_err());
    assert!(!state.can_undo());
}

#[test]
fn blocked_rename_keeps_each_input_and_reports_the_reason_before_creation() {
    let (_dir, mut state, library) = fixture();
    let draft = picker(&mut state, &library, BOX);
    let rename = Rename::begin(&mut state, SPINNER).unwrap();
    rename.edit(&mut state, "Spinner name").unwrap();
    let error = state.ensure_name_ready().unwrap_err();
    assert_eq!(
        draft.selection(&state).unwrap().blocked(&state).as_deref(),
        Some(error)
    );
    assert!(draft.apply(&mut state, &library).is_err());
    assert_eq!(state.pending_rename().unwrap().1, "Spinner name");
    assert_eq!(
        draft.selection(&state).unwrap().model_input(),
        Some((ARCH, "Box"))
    );
    rename.cancel(&mut state).unwrap();
    assert!(state.ensure_can_leave().is_err());
    draft.apply(&mut state, &library).unwrap();
    assert!(state.ensure_can_leave().is_ok());
}

#[test]
fn creating_an_empty_object_consumes_the_draft_only_after_success() {
    let (dir, mut state, _library) = fixture();
    let mut empty = ObjectDraft::begin(&state);
    assert!(empty.create_empty(&mut state).is_err());
    empty.name = "灯".into();
    state.search_objects(&format!("#{SPINNER}"));
    let entity = empty.create_empty(&mut state).unwrap();
    let manifest = fs::read(dir.0.join("project.xgc")).unwrap();
    assert!(empty.create_empty(&mut state).is_err(), "空对象被重复创建");
    assert_eq!(state.scene_view().unwrap().object_query(), "");
    assert_eq!(state.selected(), Some(entity));
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(manifest, fs::read(dir.0.join("project.xgc")).unwrap());
}

#[cfg(windows)]
#[test]
#[ignore = "需要 XGC_COMPONENT_PROJECT，仅在另存的 XGame 副本里写入沙盒场景"]
fn xgame_sandbox_cancel_create_undo_and_reopen() {
    use crate::play::native_tests::{assert_project_unchanged, env_path, project_files};
    let source = env_path("XGC_COMPONENT_PROJECT");
    let originals = project_files(&source);
    let tmp = Scratch::new();
    let root = tmp.0.join("创建对象");
    let mut state = EditorState::load(&source, false).unwrap();
    state.save_project_as(&root).unwrap();
    state.open_scene("scenes/sandbox.json").unwrap();
    let disk = project_files(&root);
    let before = state.world().world_data();
    state.search_objects("no-such-object");
    let mut empty = ObjectDraft::begin(&state);
    empty.name = "路灯".into();
    drop(empty);
    assert_eq!(state.scene_view().unwrap().object_query(), "no-such-object");
    let files = state.browser_assets().files;
    let project = state.project.as_ref().unwrap();
    let library = Library::collect(project.root(), &files, &project.manifest().search_paths);
    let model = Picker::model(&mut state, &library, Some(BOX)).unwrap();
    for _ in 0..5 {
        let selection = state.resource_selection().unwrap();
        assert!(selection.ready());
        assert_eq!(selection.model_input(), Some(("", "Box")));
        assert_eq!(state.world().world_data(), before);
    }
    assert_project_unchanged(&root, &disk);
    let Change::Created(object) = model.apply(&mut state, &library).unwrap() else {
        panic!()
    };
    assert_eq!(state.selected(), Some(object));
    assert!(state
        .scene_view()
        .unwrap()
        .outline()
        .index(object)
        .is_some());
    assert_eq!(name(&state, object), Some("Box"));
    let guid = library.reference(BOX).unwrap();
    assert!(guid.starts_with("guid://"));
    assert_eq!(Binding::Model.current(&state, object), Some(guid));
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
    assert!(state.redo().unwrap());
    state.save().unwrap();
    let mut reopened = EditorState::open(&root).unwrap();
    reopened.open_scene("scenes/sandbox.json").unwrap();
    assert_eq!(name(&reopened, object), Some("Box"));
    assert_eq!(Binding::Model.current(&reopened, object), Some(guid));
    let saved = project_files(&root);
    assert_eq!(
        disk.keys().collect::<Vec<_>>(),
        saved.keys().collect::<Vec<_>>()
    );
    let changed = disk
        .iter()
        .filter(|(p, v)| saved.get(*p) != Some(*v))
        .map(|(p, _)| p.to_string_lossy().replace('\\', "/"))
        .collect::<Vec<_>>();
    assert_eq!(changed, ["project.xgc", "scenes/sandbox.json"]);
    println!(
        "created #{} Box {} input files {} changed {:?}",
        object,
        guid,
        originals.len(),
        changed
    );
    assert_project_unchanged(&source, &originals);
}
