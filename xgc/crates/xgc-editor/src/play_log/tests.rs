//! 无窗口复验日志、历史定位和步间重载。脚本事件由真实试玩产生。
use super::{
    filter::{Filter, Source},
    source::SourceView,
    EditorState,
};
use crate::{
    fixtures::{
        play::{fixture, fixture_with_slots, ID, REFERENCE, SCRIPT},
        static_project,
    },
    scratch::Scratch,
    script_editor::ScriptEditor,
};
use std::{
    fs,
    time::{Duration, Instant},
};

const FAILED: &str = "function update(ctx)\n error('test failure')\nend";

fn paused(code: &str) -> (Scratch, EditorState) {
    let tmp = static_project();
    fixture(&tmp.0, code);
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.play(Default::default()).unwrap();
    state.pause();
    (tmp, state)
}

#[test]
fn records_filter_before_collapse_and_pair_clicks_only_on_the_same_target() {
    let (tmp, mut state) = paused(FAILED);
    for _ in 0..3 {
        assert!(state.step().is_err());
    }
    fs::write(tmp.0.join(SCRIPT), "function update(ctx) end").unwrap();
    assert_eq!(state.poll_script_reload().unwrap(), 1);
    let mut filter = Filter {
        source: Source::Scripts,
        errors: Some(true),
        query: "  计数.LUA ".into(),
    };
    let (rows, counts) = filter.rows(&state, true);
    assert_eq!(counts, [1, 3]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].count, 3);
    let record = rows[0].record();
    for value in [
        "test failure",
        "Step 3",
        SCRIPT,
        "Line 2",
        REFERENCE,
        "paths[0]",
        "Recorded line",
        "stack traceback",
    ] {
        assert!(record.contains(value), "{value} 缺失 {record}");
    }
    let first = rows[0].press(2., true);
    let (all, _) = filter.rows(&state, false);
    assert_eq!(all.len(), 3);
    assert!(first.activates(&all[0], true, 2.1, 0.3));
    assert!(!first.activates(&all[0], false, 2.1, 0.3));
    assert!(!first.activates(&all[1], true, 2.1, 0.3));
    assert!(!first.activates(&all[0], true, 1.9, 0.3));
    assert!(!first.activates(&all[0], true, 2.4, 0.3));
    filter.errors = Some(false);
    assert_eq!(filter.rows(&state, true).0.len(), 1);
    filter.source = Source::Assets;
    assert_eq!(filter.rows(&state, true).1, [0, 0]);
    filter.source = Source::All;
    filter.query = "no matching events".into();
    assert_eq!(filter.rows(&state, true).1, [0, 0]);
    assert!(!state.is_dirty());
}

#[test]
fn historical_source_tracks_the_project_reference_and_actual_bytes() {
    let (tmp, mut state) = paused(FAILED);
    assert!(state.step().is_err());
    let issue = &state.play_log.entries[0].1;
    let mut view = SourceView::new(&state, issue).unwrap();
    let editor = ScriptEditor::default();
    assert_eq!(view.differs(), Some(false));
    assert_eq!(view.excerpt.as_deref(), Some(" error('test failure')"));
    assert!(view
        .location(&state)
        .unwrap()
        .replace('\\', "/")
        .ends_with("/Scripts/计数.lua:2:1"));
    let file = tmp.0.join(SCRIPT);
    fs::write(&file, "-- changed").unwrap();
    assert_eq!(
        view.launch(&state, &editor),
        Err("File changed. Refresh before opening.")
    );
    view.refresh(&state);
    assert_eq!(view.differs(), Some(true));
    assert_eq!(view.line, Some(2));
    assert_eq!(view.disk.as_ref().unwrap().0.lines.len(), 1);
    let meta = tmp.0.join(format!("{SCRIPT}.meta"));
    let other = tmp.0.join("other.lua.meta");
    fs::copy(&file, tmp.0.join("other.lua")).unwrap();
    fs::copy(&meta, &other).unwrap();
    assert!(view.location(&state).is_err());
    assert!(view
        .launch(&state, &editor)
        .unwrap_err()
        .contains("reference changed"));
    fs::remove_file(&meta).unwrap();
    view.refresh(&state);
    assert!(view.disk.is_none());
    fs::rename(other, meta).unwrap();
    fs::write(&file, FAILED).unwrap();
    state.stop();
    state.open_scene("empty.json").unwrap();
    view.refresh(&state);
    assert_eq!(view.differs(), Some(false));
    let reopened = EditorState::open(&tmp.0).unwrap();
    assert!(view.location(&reopened).is_err());
    assert!(view
        .launch(&reopened, &editor)
        .unwrap_err()
        .contains("Project changed"));
    view.refresh(&reopened);
    assert!(view.disk.is_none());
    assert_eq!(fs::read_to_string(file).unwrap(), FAILED);
}

#[test]
fn paused_reload_keeps_the_active_hook_and_only_the_current_play_deadline() {
    let start="function start(ctx) state_set(ctx,'n',0) end\nfunction update(ctx) local n=state_get(ctx,'n')+1 state_set(ctx,'n',n) set_pos(ctx,n,0,0) end";
    let (tmp, mut state) = paused(start);
    let file = tmp.0.join(SCRIPT);
    let now = Instant::now();
    let interval = Duration::from_secs(1);
    let scan = (interval, None);
    assert_eq!(state.scan_play_scripts(now), Some(scan.clone()));
    state.step().unwrap().unwrap();
    let broken = "-- 上一行\nlocal = 10\n";
    fs::write(&file, broken).unwrap();
    assert_eq!(
        state.scan_play_scripts(now + interval / 2),
        Some((interval / 2, None))
    );
    assert!(state.play_log.entries.is_empty());
    assert!(state
        .scan_play_scripts(now + interval)
        .unwrap()
        .1
        .unwrap()
        .contains("Script reload failed"));
    state.play_log.clear_history(true);
    let (step, issue, script) = state.running_previous_script().unwrap();
    assert_eq!(*step, 1);
    assert_eq!(issue.line, Some(2));
    assert_eq!(
        script.active,
        Some(xgc_asset::content_digest(start.as_bytes()))
    );
    assert_eq!(
        script.attempted,
        Some(xgc_asset::content_digest(broken.as_bytes()))
    );
    assert_eq!(script.line_text.as_deref(), Some("local = 10"));
    assert_eq!(
        state.scan_play_scripts(now + interval * 2),
        Some(scan.clone())
    );
    state.step().unwrap().unwrap();
    assert_eq!(state.entity_position(ID).unwrap()[0], 2.);
    let fixed = start.replace("'n',0", "'n',999").replace("+1 ", "+10 ");
    fs::write(&file, fixed).unwrap();
    assert!(state
        .scan_play_scripts(now + interval * 3)
        .unwrap()
        .1
        .unwrap()
        .starts_with("Reloaded 1"));
    assert!(state.is_paused());
    assert!(state.running_previous_script().is_none());
    assert_eq!(
        state.play_log.entries[0]
            .1
            .script
            .as_ref()
            .unwrap()
            .recovered,
        Some(2)
    );
    assert_eq!(state.play_log.error_count(), 0);
    state.step().unwrap().unwrap();
    assert_eq!(state.entity_position(ID).unwrap()[0], 12.);
    state.stop();
    assert!(state.scan_play_scripts(now + interval * 4).is_none());
    state.play(Default::default()).unwrap();
    assert_eq!(
        state.scan_play_scripts(now + interval * 3 + interval / 2),
        Some(scan)
    );
    assert!(state.play_log.entries.is_empty());
}

#[test]
fn unresolved_faults_keep_their_slot_hook_and_recovery_step() {
    let tmp = static_project();
    const OTHER: &str = "Scripts/other.lua";
    fixture_with_slots(
        &tmp.0,
        "local n=0 function update(ctx) n=n+1 if n==1 then error('once') end end",
        vec![REFERENCE.into(), String::new(), OTHER.into()],
    );
    let other = tmp.0.join(OTHER);
    fs::write(&other, "local = 10").unwrap();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.play(Default::default()).unwrap();
    state.pause();
    assert!(state.step().is_err());
    assert_eq!(state.play_log.error_count(), 2);
    assert!(state.step().is_err());
    assert_eq!(state.play_log.error_count(), 1);
    state.play_log.clear_history(true);
    assert_eq!(state.play_log.entries.len(), 1);
    let (step, issue) = &state.play_log.entries[0];
    assert_eq!(*step, 2);
    assert_eq!(issue.reference, OTHER);
    assert_eq!(issue.script.as_ref().unwrap().slot, Some(2));
    fs::write(other, "function update(ctx) end").unwrap();
    state.step().unwrap().unwrap();
    assert_eq!(state.play_log.error_count(), 0);
    assert_eq!(
        state.play_log.entries[0]
            .1
            .script
            .as_ref()
            .unwrap()
            .recovered,
        Some(3)
    );
    state.play_log.clear_history(true);
    assert!(state.play_log.entries.is_empty());
    let (_tmp, mut state) =
        paused("function start(ctx) error('start failed') end\nfunction update(ctx) end");
    assert!(state.step().is_err());
    let _ = state.step();
    assert_eq!(state.play_log.error_count(), 1);
}

#[test]
fn model_and_material_errors_are_bounded_and_reset_on_the_next_play() {
    use xgc_world::{AudioSource, Material, MeshRenderer, World};
    let mut world = World::new();
    world.spawn((
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Material::default(),
    ));
    world.spawn((
        MeshRenderer {
            model: "lost.glb".into(),
        },
        Material {
            asset: "lost.mat".into(),
            ..Default::default()
        },
    ));
    let mut state = EditorState::new(world);
    state.play(Default::default()).unwrap();
    assert_eq!(state.play_log.entries.len(), 2);
    for ((step, issue), path) in state.play_log.entries.iter().zip(["lost.glb", "lost.mat"]) {
        assert_eq!(*step, 0);
        assert_eq!(issue.reference, path);
        assert!(issue.binding(&state).is_some());
    }
    state.stop();
    for _ in 0..260 {
        state.world.spawn((AudioSource {
            clip: "missing.wav".into(),
            ..Default::default()
        },));
    }
    state.play(Default::default()).unwrap();
    assert_eq!(state.play_log.entries.len(), 256);
    assert!(state
        .play_log
        .entries
        .iter()
        .all(|(_, issue)| issue.reference == "missing.wav"));
    state.stop();
    state.world = World::new();
    state.play(Default::default()).unwrap();
    assert!(state.play_log.entries.is_empty());
}
