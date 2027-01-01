//! 从资源槽检查草稿与离开请求。每例只在临时工程模拟外部作者的改动。
use super::*;
use crate::resource_ops::selection::create::{Draft, Handle};
use crate::scene_ops::draft::{Choice, Destination, Outcome, Review};

const ADD: Binding = Binding::Script(None);
const SLOT: Binding = Binding::Script(Some(0));

fn draft(state: &EditorState) -> &Draft {
    state.resource_selection().unwrap().script_draft().unwrap()
}

fn begin(state: &mut EditorState, name: &str, text: &str) -> (Picker, Handle) {
    let (picker, _) = select(state, ADD, START);
    let handle = picker.new_script(state).unwrap();
    handle.edit_name(state, name).unwrap();
    handle.edit_source(state, text).unwrap();
    (picker, handle)
}

#[test]
fn lua_create_checks_the_draft_without_execution_or_mounting() {
    let tmp = script_project(&[]);
    let disk = snapshot(&tmp.0);
    let mut state = open(&tmp, SPINNER);
    let before = state.world().world_data();
    let code = "error('must not run')\r\nfunction update(ctx) end";
    let (picker, handle) = begin(&mut state, "", code);
    let ptr = draft(&state).source().as_ptr();
    let checked = handle.check(&mut state).unwrap();
    assert!(checked.error.is_none());
    assert_eq!(checked.source.as_ptr(), ptr);
    assert_eq!(checked.line(2), Some("function update(ctx) end"));
    assert!(handle.review(&mut state).is_err());
    handle.edit_name(&mut state, "Actions").unwrap();
    assert_eq!(handle.review(&mut state).unwrap(), "Scripts/Actions.lua");
    let (library, _) = index(&state);
    assert!(!picker.selection(&state).unwrap().ready());
    assert!(picker.apply(&mut state, &library).is_err());
    assert!(mounts(&state).is_empty());
    assert_eq!(before, state.world().world_data());
    assert!(!state.is_dirty() && !state.can_undo() && !state.is_playing());
    assert!(snapshot(&tmp.0) == disk);
}

#[test]
fn lua_create_detects_syntax_and_file_conflicts_without_losing_input() {
    let tmp = script_project(&[]);
    let mut state = open(&tmp, SPINNER);
    let (_, handle) = begin(&mut state, "Guard.lua", " \n");
    assert!(handle.check(&mut state).is_err());
    assert!(draft(&state).checked().is_none());
    handle
        .edit_source(&mut state, "-- 控制\r\nlocal n =")
        .unwrap();
    assert!(handle.review(&mut state).is_err());
    let check = draft(&state).checked().unwrap();
    assert_eq!(check.error_line(), Some(2));
    assert_eq!(check.line(2), Some("local n ="));
    let code = "local n = 3";
    handle.edit_source(&mut state, code).unwrap();
    assert!(draft(&state).checked().is_none());
    let path = handle.review(&mut state).unwrap();
    assert_eq!(path, "Scripts/Guard.lua");
    assert!(!tmp.0.join(&path).exists());
    fs::write(tmp.0.join(&path), "other author").unwrap();
    let disk = snapshot(&tmp.0);
    assert!(handle
        .review(&mut state)
        .unwrap_err()
        .contains("File already exists"));
    assert_eq!(draft(&state).name(), "Guard.lua");
    assert_eq!(draft(&state).source(), code);
    handle.edit_name(&mut state, "改名").unwrap();
    assert_eq!(handle.review(&mut state).unwrap(), "Scripts/改名.lua");
    assert!(snapshot(&tmp.0) == disk);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn lua_create_draft_survives_switch_close_play_and_discard_cancel() {
    let tmp = script_project(&[]);
    let mut state = open(&tmp, SPINNER);
    let mut close = Review::new(Destination::Close, &mut state);
    let disk = snapshot(&tmp.0);
    let (picker, handle) = begin(&mut state, "Guard", "return 42");
    assert!(state.play(Default::default()).is_err());
    assert!(state.open_scene("empty.json").is_err());
    assert!(!close.current(&state));
    for choice in [Choice::Save, Choice::Copy, Choice::Discard] {
        assert!(close.decide(&mut state, choice).is_err());
    }
    assert!(matches!(
        close.decide(&mut state, Choice::Cancel),
        Ok(Outcome::Cancel)
    ));
    assert!(picker.close(&mut state).is_err());
    assert!(picker.cancel(&mut state).is_err());
    assert_eq!(state.current_scene(), Some("showcase.json"));
    assert!(!state.is_playing() && !state.is_dirty());
    let first = handle.back(&mut state).unwrap().unwrap();
    first.keep(&mut state).unwrap();
    assert!(first.discard(&mut state).is_err());
    assert!(draft(&state).confirmation().is_none());
    assert_eq!(draft(&state).source(), "return 42");
    let second = handle.back(&mut state).unwrap().unwrap();
    assert!(first.discard(&mut state).is_err());
    second.discard(&mut state).unwrap();
    assert!(picker.selection(&state).unwrap().script_draft().is_none());
    assert!(state.ensure_can_leave().is_ok());
    assert!(snapshot(&tmp.0) == disk);
    state.open_scene("empty.json").unwrap();
    assert!(handle.edit_name(&mut state, "Gone").is_err());
}

#[test]
fn lua_create_stale_confirmation_cannot_drop_updated_or_reopened_text() {
    let tmp = script_project(&[START]);
    let mut state = open(&tmp, SPINNER);
    let (picker, handle) = begin(&mut state, "Old", "");
    assert!(state.ensure_can_leave().is_err());
    let confirm = handle.back(&mut state).unwrap().unwrap();
    handle.edit_name(&mut state, "").unwrap();
    assert!(confirm.discard(&mut state).is_err());
    assert!(state.ensure_can_leave().is_ok());
    handle.edit_source(&mut state, "return 1").unwrap();
    let stale = handle.back(&mut state).unwrap().unwrap();
    handle.edit_source(&mut state, "return 2").unwrap();
    assert!(stale.discard(&mut state).is_err());
    assert!(state.ensure_can_leave().is_err());
    let outdated = handle.back(&mut state).unwrap().unwrap();
    picker.hide(&mut state).unwrap();
    let picker = state.resource_selection().unwrap().picker();
    assert!(outdated.discard(&mut state).is_err());
    assert!(handle.edit_source(&mut state, "overwritten").is_err());
    assert!(handle.back(&mut state).is_err());
    assert!(handle.check(&mut state).is_err());
    let restored = draft(&state).handle();
    assert_eq!(draft(&state).source(), "return 2");
    assert!(draft(&state).confirmation().is_none());
    let discard = restored.back(&mut state).unwrap().unwrap();
    discard.discard(&mut state).unwrap();
    let reopened = picker.new_script(&mut state).unwrap();
    reopened.edit_source(&mut state, "return 2").unwrap();
    assert!(discard.discard(&mut state).is_err());
    assert!(restored.edit_source(&mut state, "return 3").is_err());
    assert_eq!(draft(&state).source(), "return 2");
    assert_eq!(mounts(&state), [START]);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn lua_create_empty_draft_returns_directly_and_blocks_hidden_picker_commands() {
    let tmp = script_project(&[START, END]);
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, SLOT, END);
    picker.search(&mut state, "end.").unwrap();
    let reader = picker.expand_source(&mut state).unwrap();
    assert!(picker.new_script(&mut state).is_err());
    reader.back(&mut state).unwrap();
    let draft = picker.new_script(&mut state).unwrap();
    assert!(draft.back(&mut state).unwrap().is_none());
    let handle = picker.new_script(&mut state).unwrap();
    handle.edit_name(&mut state, "Run").unwrap();
    let files = state.browser_assets().files;
    assert!(picker.new_script(&mut state).is_err());
    assert!(picker.expand_source(&mut state).is_err());
    assert!(picker.apply(&mut state, &library).is_err());
    assert!(picker.clear(&mut state).is_err());
    assert!(picker.search(&mut state, "Jumper").is_err());
    assert!(picker.choose(&mut state, &library, START).is_err());
    assert!(picker.find_broken(&mut state).is_err());
    assert!(picker.refresh(&mut state, &library, &files).is_err());
    assert!(Picker::model(&mut state, &library, None).is_err());
    assert!(Picker::open(&mut state, &library, &files, Target::References(ADD), None).is_err());
    handle
        .back(&mut state)
        .unwrap()
        .unwrap()
        .discard(&mut state)
        .unwrap();
    let original = picker.selection(&state).unwrap();
    assert_eq!(original.path(), Some(END));
    assert_eq!(original.query(), "end.");
    assert_eq!(original.original(), Some(START));
    assert_eq!(original.slot(), SLOT);
    assert!(original.ready());
    assert_eq!(mounts(&state), [START, END]);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn lua_create_rejects_non_script_and_reference_targets() {
    let tmp = script_project(&[START]);
    let mut state = open(&tmp, SPINNER);
    let (library, files) = index(&state);
    let refs = Picker::open(
        &mut state,
        &library,
        &files,
        Target::References(ADD),
        Some(START),
    )
    .unwrap();
    assert!(refs.new_script(&mut state).is_err());
    let model = Picker::model(&mut state, &library, None).unwrap();
    assert!(model.new_script(&mut state).is_err());
    let (picker, _) = select(&mut state, SLOT, START);
    state.select(None);
    assert!(picker.new_script(&mut state).is_err());
    assert!(picker.selection(&state).unwrap().script_draft().is_none());
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn lua_create_preview_rejects_unsafe_names_orphan_metadata_and_nested_projects() {
    let tmp = script_project(&[]);
    let mut state = open(&tmp, SPINNER);
    let (_, handle) = begin(&mut state, "", "return 1");
    let disk = snapshot(&tmp.0);
    for name in [
        "",
        "../escape",
        "..\\escape",
        "dir/test",
        "dir\\test",
        "CON.lua",
        "x:stream",
        "name.",
        " file ",
        ".lua",
        ".hidden",
        "file .lua",
        "a\tb",
        "NUL.txt",
    ] {
        handle.edit_name(&mut state, name).unwrap();
        let result = handle.review(&mut state);
        assert!(result.is_err(), "{name:?} -> {result:?}");
    }
    assert!(snapshot(&tmp.0) == disk);
    let scripts = tmp.0.join("Scripts");
    fs::write(scripts.join("Other.lua.meta"), "other author").unwrap();
    handle.edit_name(&mut state, "Other").unwrap();
    let disk = snapshot(&tmp.0);
    assert!(handle.review(&mut state).unwrap_err().contains("Metadata"));
    assert!(snapshot(&tmp.0) == disk);
    fs::write(scripts.join("project.xgc"), "nested").unwrap();
    handle.edit_name(&mut state, "Child").unwrap();
    let disk = snapshot(&tmp.0);
    assert!(handle.review(&mut state).is_err());
    assert!(snapshot(&tmp.0) == disk);
    assert_eq!(draft(&state).source(), "return 1");
    assert_eq!(draft(&state).name(), "Child");
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn lua_create_preview_uses_the_registered_folder_and_rechecks_manifest() {
    let tmp = script_project(&[]);
    let manifest = tmp.0.join("project.xgc");
    let mut config = xgc_store::load_project(&manifest).unwrap();
    config.content.scripts = "Assets/逻辑".into();
    xgc_store::save_project(&manifest, &config).unwrap();
    let mut state = open(&tmp, SPINNER);
    let (_, handle) = begin(&mut state, "按键", "return 1");
    let disk = snapshot(&tmp.0);
    let target = "Assets/逻辑/按键.lua";
    assert_eq!(handle.review(&mut state).unwrap(), target);
    assert!(!tmp.0.join("Assets").exists());
    assert!(snapshot(&tmp.0) == disk);
    config.next_entity_id += 1;
    xgc_store::save_project(&manifest, &config).unwrap();
    assert_eq!(handle.review(&mut state).unwrap(), target);
    config.content.scripts = "Scripts".into();
    xgc_store::save_project(&manifest, &config).unwrap();
    assert!(handle.review(&mut state).is_err());
    fs::write(&manifest, "changed").unwrap();
    assert!(handle.review(&mut state).is_err());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), "changed");
    assert_eq!(draft(&state).name(), "按键");
    assert_eq!(draft(&state).source(), "return 1");
    assert!(!tmp.0.join("Assets").exists() && !tmp.0.join("Scripts/按键.lua").exists());
}

#[test]
fn lua_create_selection_and_slot_changes_preserve_input_and_refuse_the_wrong_target() {
    let tmp = script_project(&[START, SPIN, END]);
    let mut state = open(&tmp, SPINNER);
    let slot = Binding::Script(Some(1));
    let (picker, library) = select(&mut state, slot, SPIN);
    let handle = picker.new_script(&mut state).unwrap();
    handle.edit_name(&mut state, "Player").unwrap();
    handle.edit_source(&mut state, "return 3").unwrap();
    assert_eq!(handle.review(&mut state).unwrap(), "Scripts/Player.lua");
    state.select(None);
    assert!(handle.review(&mut state).is_err());
    state.select(Some(SPINNER));
    assert!(handle.review(&mut state).is_ok());
    let new = [END, START, SPIN].map(|s| Value::String(s.into()));
    state
        .edit_field(SPINNER, Script::ID.0, "paths", Value::List(new.into()))
        .unwrap();
    assert!(handle.review(&mut state).is_err());
    assert_eq!(draft(&state).source(), "return 3");
    assert!(picker.apply(&mut state, &library).is_err());
    handle
        .back(&mut state)
        .unwrap()
        .unwrap()
        .discard(&mut state)
        .unwrap();
    assert!(picker.apply(&mut state, &library).is_err() && picker.clear(&mut state).is_err());
    assert_eq!(mounts(&state), [END, START, SPIN]);
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(mounts(&state), [START, SPIN, END]);
    assert!(!tmp.0.join("Scripts/Player.lua").exists());
}

#[test]
fn lua_create_project_and_copy_requests_cannot_leave_a_hidden_draft_behind() {
    use crate::scene_ops::project::{Action, Identity, ProjectRequest};
    let tmp = script_project(&[START]);
    let other = script_project(&[END]);
    let scratch = Scratch::new();
    let mut state = open(&tmp, SPINNER);
    let target = scratch.0.join("Copy");
    let copy = state.review_project_copy(&target).unwrap();
    let request = ProjectRequest {
        path: other.0.join("project.xgc"),
        action: Action::Open {
            replaced: None,
            identity: Box::new(Identity::read(&other.0).unwrap()),
        },
    };
    let (picker, _) = begin(&mut state, "Guard", "return 42");
    picker.hide(&mut state).unwrap();
    let disk = snapshot(&tmp.0);
    let detached = scratch.0.join("detached.json");
    assert!(request.open_clean(&mut state).is_err());
    assert!(state.save_as(&detached).is_err());
    assert!(state.accept_project_copy(&copy).is_err());
    assert!(state.save_project_as(&target).is_err());
    assert!(!target.exists() && !detached.exists());
    assert!(snapshot(&tmp.0) == disk);
    assert_eq!(mounts(&state), [START]);
    assert_eq!(draft(&state).source(), "return 42");
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn lua_create_check_and_hide_keep_the_exact_program_and_target() {
    let tmp = script_project(&[]);
    let mut state = open(&tmp, SPINNER);
    let code = "function update(ctx)\n    if ui_clicked(ctx, self_id(ctx)) then\n        log(ctx, 'Continue')\n    end\nend";
    let (mut picker, handle) = begin(&mut state, "Actions", code);
    assert!(handle.check(&mut state).unwrap().error.is_none());
    let disk = snapshot(&tmp.0);
    for _ in 0..3 {
        picker.hide(&mut state).unwrap();
        assert!(picker.selection(&state).is_err());
        let selection = state.resource_selection().unwrap();
        picker = selection.picker();
        assert_eq!(selection.target().entity(), Some(SPINNER));
        assert_eq!(selection.slot(), ADD);
        let text = draft(&state);
        assert_eq!(text.name(), "Actions");
        assert_eq!(text.checked().unwrap().source, code);
        let restored = text.handle();
        assert_eq!(restored.review(&mut state).unwrap(), "Scripts/Actions.lua");
    }
    assert!(snapshot(&tmp.0) == disk);
    assert!(mounts(&state).is_empty() && !state.can_undo());
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，只读 XGame 的 #35 脚本槽与登记目录"]
fn lua_create_xgame_camera_draft_preserves_the_existing_script_and_history() {
    let source = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let disk = snapshot(&source);
    let mut state = EditorState::load(&source, false).unwrap();
    let camera = EntityId::from_raw(35);
    state.select(Some(camera));
    let before = state.world().world_data();
    let reference = SLOT.current(&state, camera).unwrap().to_owned();
    let (picker, library) = select(&mut state, SLOT, &reference);
    picker.search(&mut state, "CameraFollow").unwrap();
    let handle = picker.new_script(&mut state).unwrap();
    handle
        .edit_source(&mut state, "error('preview must not run')")
        .unwrap();
    handle.edit_name(&mut state, "CameraFollow").unwrap();
    assert!(handle
        .review(&mut state)
        .unwrap_err()
        .contains("File already exists"));
    handle.edit_name(&mut state, "新相机").unwrap();
    let path = handle.review(&mut state).unwrap();
    assert_eq!(path, "Scripts/新相机.lua");
    assert!(picker.apply(&mut state, &library).is_err());
    picker.hide(&mut state).unwrap();
    let picker = state.resource_selection().unwrap().picker();
    let restored = draft(&state).handle();
    restored
        .back(&mut state)
        .unwrap()
        .unwrap()
        .keep(&mut state)
        .unwrap();
    assert_eq!(draft(&state).source(), "error('preview must not run')");
    restored
        .back(&mut state)
        .unwrap()
        .unwrap()
        .discard(&mut state)
        .unwrap();
    let sel = picker.selection(&state).unwrap();
    assert_eq!(sel.query(), "CameraFollow");
    assert_eq!(sel.path(), Some("Scripts/CameraFollow.lua"));
    assert_eq!(sel.original(), Some(reference.as_str()));
    picker.cancel(&mut state).unwrap();
    assert!(snapshot(&source) == disk);
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_playing() && !state.is_dirty() && !state.can_undo());
    eprintln!("Main Camera #35 {reference}, draft {path}, no file created");
}

#[test]
fn lua_create_checks_hidden_components_even_below_a_missing_folder() {
    let tmp = script_project(&[]);
    let path = tmp.0.join("project.xgc");
    let mut config = xgc_store::load_project(&path).unwrap();
    config.content.scripts = "Missing/.hidden/Logic".into();
    xgc_store::save_project(&path, &config).unwrap();
    let mut state = open(&tmp, SPINNER);
    let (_, handle) = begin(&mut state, "Walk", "return 2");
    let result = handle.review(&mut state);
    assert!(
        result.is_err(),
        "预览会把脚本引向资源列表无法显示的目录 {result:?}"
    );
    assert!(!tmp.0.join("Missing").exists());
    assert_eq!(draft(&state).source(), "return 2");
}

#[test]
fn lua_create_saving_the_scene_preserves_a_draft_and_its_pending_confirmation() {
    let tmp = script_project(&[START]);
    let mut state = open(&tmp, SPINNER);
    let (change, library) = select(&mut state, SLOT, END);
    change.apply(&mut state, &library).unwrap();
    let (picker, handle) = begin(&mut state, "NewFile", "return 1");
    let pending = handle.back(&mut state).unwrap().unwrap();
    state.save().unwrap();
    assert!(!state.is_dirty() && state.can_undo());
    assert_eq!(mounts(&EditorState::open(&tmp.0).unwrap()), [END]);
    assert!(state.ensure_can_leave().is_err());
    assert_eq!(draft(&state).name(), "NewFile");
    pending.keep(&mut state).unwrap();
    assert_eq!(draft(&state).source(), "return 1");
    assert!(picker.close(&mut state).is_err());
    assert!(!tmp.0.join("Scripts/NewFile.lua").exists());
}

#[test]
fn lua_create_reference_jump_cannot_discard_a_pending_script() {
    let tmp = script_project(&[START]);
    let mut state = open(&tmp, SPINNER);
    let (picker, _) = select(&mut state, SLOT, START);
    let row = picker.selection(&state).unwrap().usages()[0].clone();
    let handle = picker.new_script(&mut state).unwrap();
    handle.edit_source(&mut state, "return 1").unwrap();
    assert!(state.locate_resource(&row).is_err());
    assert!(!state.can_return_to_references());
    assert_eq!(draft(&state).source(), "return 1");
    handle
        .back(&mut state)
        .unwrap()
        .unwrap()
        .discard(&mut state)
        .unwrap();
    assert!(matches!(
        state.locate_resource(&row),
        Ok(selection::Visit::Located)
    ));
    assert_eq!(state.selected(), Some(SPINNER));
    assert!(!state.is_dirty() && !state.can_undo());
}
