//! 从脚本发起真实切场请求，区分目标读取失败、同址替换、重新登记和正常重试。
use crate::{
    fixtures::{
        play::{fixture, ID},
        replace_game, static_project,
    },
    play_log::Kind,
    scratch::Scratch,
    EditorState,
};
use std::{fs, time::Duration};

fn playing() -> (Scratch, EditorState) {
    let dir = static_project();
    fixture(
        &dir.0,
        "function update(ctx) load_scene(ctx,'empty.json') end",
    );
    let mut state = EditorState::open(&dir.0).unwrap();
    state.select(Some(ID));
    state.toggle_inspector_pin();
    state.play(Default::default()).unwrap();
    state.toggle_inspector_pin();
    (dir, state)
}

fn check_rejection(state: &EditorState) {
    assert_eq!(
        state.play_scene_generation(),
        Some(0),
        "错误来源不能替换当前世界"
    );
    assert_eq!(state.selected(), Some(ID));
    assert_eq!(state.inspector_pin(), Some(ID));
    assert_eq!(state.script_entity_count(), 1);
    let entries = &state.play_log.entries;
    assert_eq!(entries.len(), 1, "Play Log 没有在原场景记录本次失败");
    let (step, issue) = &entries[0];
    assert_eq!(*step, 1);
    assert_eq!(issue.scene, "showcase.json");
    assert!(issue.kind == Kind::Runtime && issue.message.contains("empty.json"));
}

#[test]
fn broken_scene_records_one_failure_and_allows_retry_from_the_current_world() {
    let (dir, mut state) = playing();
    let path = dir.0.join("empty.json");
    let before = fs::read(&path).unwrap();
    fs::write(&path, b"{broken").unwrap();
    let dt = Duration::from_secs_f32(1. / 60.);
    state.advance_play(dt).unwrap();
    check_rejection(&state);
    assert_eq!(fs::read(&path).unwrap(), b"{broken");
    fs::write(&path, before).unwrap();
    state.advance_play(dt).unwrap();
    assert_eq!(state.play_scene_generation(), Some(1));
    assert!(state.selected().is_none() && state.inspector_pin().is_none());
    assert_eq!(state.play_log.entries.len(), 1);
    state.stop();
    assert_eq!(state.selected(), Some(ID));
    assert_eq!(state.inspector_pin(), Some(ID));
    assert_eq!(state.current_scene(), Some("showcase.json"));
}

#[test]
fn changed_game_during_play_cannot_provide_the_next_scene() {
    let (dir, mut state) = playing();
    replace_game(&dir.0);
    state.pause();
    state.step().unwrap();
    check_rejection(&state);
}

#[test]
fn remapped_scene_during_play_cannot_provide_the_next_world() {
    let (dir, mut state) = playing();
    let path = dir.0.join("project.xgc");
    let mut current = xgc_store::load_project(&path).unwrap();
    let catalog = &mut current.scene_catalog;
    let name = "renamed.json".to_owned();
    for scene in &mut catalog.build_order {
        if scene == "empty.json" {
            *scene = name.clone();
        }
    }
    catalog
        .files
        .iter_mut()
        .find(|row| row.world == "empty.json")
        .unwrap()
        .scene = name;
    xgc_store::save_project(&path, &current).unwrap();
    state.pause();
    state.step().unwrap();
    check_rejection(&state);
}
