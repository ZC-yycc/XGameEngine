//! 保存点跟随编辑分支。相同修订号和相同栈深都不能单独证明草稿已经保存。
use crate::{scratch::Scratch, EditorState};
use std::fs;
use xgc_base::EntityId;
use xgc_reflect::{Component, Value};
use xgc_world::Name;

fn rename(editor: &mut EditorState, id: EntityId, name: &str) {
    editor
        .edit_field(id, Name::ID.0, "value", Value::String(name.into()))
        .unwrap();
}

#[test]
fn saved_step_tracks_field_edits_structural_edits_and_branching() {
    let scratch = Scratch::new();
    let path = scratch.0.join("场景.json");
    let mut editor = EditorState::default();
    let id = editor.spawn_entity("初始").unwrap();
    editor.save_as(&path).unwrap();
    let original = editor.world().world_data();
    rename(&mut editor, id, "Saved");
    let saved = editor.world().world_data();
    editor.save().unwrap();
    let bytes = fs::read(&path).unwrap();
    editor.add_component(id, "core.velocity").unwrap();
    assert!(editor.is_dirty());
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), saved);
    assert!(!editor.is_dirty(), "撤销回保存点应该清除修改标记");
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), original);
    assert!(editor.is_dirty(), "第一次保存已被后一次取代");
    assert!(editor.redo().unwrap());
    assert!(!editor.is_dirty());
    assert!(editor.redo().unwrap());
    assert!(editor.is_dirty());
    assert!(editor.undo().unwrap() && editor.undo().unwrap());
    rename(&mut editor, id, "另一分支");
    assert_eq!(editor.world().revision(), saved.revision);
    assert!(!editor.can_redo() && editor.is_dirty());
    assert!(editor.undo().unwrap() && editor.redo().unwrap());
    assert!(editor.is_dirty());
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn failed_component_edits_and_empty_checkpoints_preserve_redo() {
    let mut editor = EditorState::demo();
    let id = editor.entities()[0].id;
    rename(&mut editor, id, "重做目标");
    assert!(editor.undo().unwrap());
    assert!(editor.add_component(id, "missing").is_err());
    assert!(editor.remove_component(id, 0xffff).is_err());
    assert!(editor.can_redo(), "失败的命令不能丢弃重做分支");
    editor.checkpoint();
    assert!(editor.can_redo() && !editor.is_dirty() && !editor.can_undo());
    assert!(editor.redo().unwrap() && editor.is_dirty());
    assert!(editor.undo().unwrap() && !editor.is_dirty());
}

#[test]
fn trimming_history_keeps_a_reachable_save_point_and_forgets_an_evicted_one() {
    let scratch = Scratch::new();
    let mut editor = EditorState::demo();
    let id = editor.entities()[0].id;
    rename(&mut editor, id, "起点");
    editor.save_as(scratch.0.join("history.json")).unwrap();
    for i in 0..64 {
        rename(&mut editor, id, &i.to_string());
    }
    for _ in 0..64 {
        assert!(editor.is_dirty() && editor.undo().unwrap());
    }
    assert!(!editor.is_dirty() && !editor.can_undo());
    while editor.redo().unwrap() {}
    rename(&mut editor, id, "挤掉起点");
    while editor.undo().unwrap() {
        assert!(editor.is_dirty(), "被裁掉的保存点不能对应另一份内容");
    }
}

#[test]
fn grouped_drag_and_direct_writes_cannot_overwrite_a_saved_history_step() {
    let scratch = Scratch::new();
    let mut editor = EditorState::demo();
    let id = editor.entities()[1].id;
    editor.checkpoint();
    for x in [2., 3., 4.] {
        editor.set_entity_position(id, [x, 0., 0.]).unwrap();
    }
    editor.save_as(scratch.0.join("drag.json")).unwrap();
    let saved = editor.world().world_data();
    editor.set_entity_position(id, [5., 0., 0.]).unwrap();
    assert!(editor.undo().unwrap());
    assert_eq!(editor.entity_position(id), Some([4., 0., 0.]));
    assert!(!editor.is_dirty());
    editor.world_mut().unwrap().spawn(());
    assert!(editor.is_dirty() && !editor.can_redo());
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), saved);
    assert!(!editor.is_dirty());
    assert!(editor.undo().unwrap() && !editor.can_undo());
    assert!(editor.is_dirty());
}

#[test]
fn standalone_save_conflict_keeps_both_drafts_and_the_previous_save_point() {
    let scratch = Scratch::new();
    let path = scratch.0.join("shared.json");
    let mut first = EditorState::demo();
    first.save_as(&path).unwrap();
    let mut second = EditorState::open(&path).unwrap();
    let id = first.entities()[0].id;
    rename(&mut first, id, "磁盘");
    first.save().unwrap();
    let disk = fs::read(&path).unwrap();
    rename(&mut second, id, "本地");
    let local = second.world().world_data();
    assert!(second.save().unwrap_err().contains("外部修改"));
    assert!(second.save_as(&path).is_err());
    assert!(second.is_dirty() && second.can_undo());
    assert_eq!(second.world().world_data(), local);
    assert_eq!(fs::read(&path).unwrap(), disk);
    assert!(second.undo().unwrap() && !second.is_dirty());
    assert!(second.redo().unwrap() && second.is_dirty());
}

#[test]
fn history_play_stop_keeps_the_draft_selection_redo_and_saved_branch() {
    let scratch = Scratch::new();
    let file = scratch.0.join("scene.json");
    let mut state = EditorState::default();
    let id = state.spawn_entity("initial").unwrap();
    state.save_as(&file).unwrap();
    let bytes = fs::read(&file).unwrap();
    rename(&mut state, id, "draft");
    let draft = state.world().world_data();
    rename(&mut state, id, "next");
    assert!(state.undo().unwrap());
    state.select(Some(id));
    for _ in 0..2 {
        state.play(Default::default()).unwrap();
        state.select(None);
        state.pause();
        state.step().unwrap().unwrap();
        assert!(state.undo().is_err() && state.redo().is_err());
        state.stop();
        assert_eq!(state.selected(), Some(id));
        assert_eq!(state.world().world_data(), draft);
        assert!(state.can_undo() && state.can_redo() && state.is_dirty());
    }
    assert!(state.redo().unwrap() && state.undo().unwrap());
    assert_eq!(state.world().world_data(), draft);
    assert!(state.undo().unwrap() && !state.is_dirty());
    assert_eq!(fs::read(&file).unwrap(), bytes);
}
