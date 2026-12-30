//! 用真实 Fox 的脚本验证机器草稿、事务与运行时的转场结果。
use super::{
    animation::fox_project, click, text, visible_text, EditorState, EntityId, HierarchyUi,
};
use xgc_world::{AnimationState, Component, TransitionCondition, Value};

const FOX: EntityId = EntityId::from_raw(25);

fn base(state: &EditorState) -> &AnimationState {
    state
        .world()
        .get::<AnimationState>(state.world().key(FOX).unwrap())
        .unwrap()
}

fn start(project: &crate::scratch::Scratch) -> HierarchyUi<'static> {
    let mut state = EditorState::open(&project.0).unwrap();
    state.select(Some(FOX));
    let mut ui = HierarchyUi::with_state(state, 1280);
    for label in ["Window", "Animator", "Edit Graph"] {
        click(&mut ui, label);
    }
    ui
}

#[test]
fn graph_edit_threshold_survives_reopen_and_changes_the_transition() {
    let project = fox_project();
    let mut ui = start(&project);
    let before = base(&ui.app.state).clone();
    for label in ["#1", "Below", "Apply Graph"] {
        click(&mut ui, label);
    }
    let state = &mut ui.app.state;
    let edited = base(state).clone();
    assert!(matches!(
        edited.machine.transitions[0].when,
        Some(TransitionCondition::Below { value: 0.5, .. })
    ));
    assert_eq!(
        edited.machine.transitions[1..],
        before.machine.transitions[1..]
    );
    state.undo().unwrap();
    assert_eq!(base(state), &before);
    assert!(!state.can_undo());
    state.redo().unwrap();
    state.save().unwrap();
    let mut state = EditorState::open(&project.0).unwrap();
    assert_eq!(base(&state), &edited);
    state.play(Default::default()).unwrap();
    state.pause();
    state.step().unwrap();
    assert_eq!(base(&state).state, "Walk");
    state.stop();
    assert_eq!(base(&state), &edited);
}

#[test]
fn graph_edit_protects_selection_history_and_lost_source() {
    let project = fox_project();
    let mut ui = start(&project);
    click(&mut ui, "Add State");
    click(&mut ui, "Hide");
    click(&mut ui, "Graph draft");
    ui.app.state.select(None);
    click(&mut ui, "Apply Graph");
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Return to Object");
    ui.app
        .state
        .edit_field(FOX, AnimationState::ID.0, "time", Value::F64(1.0))
        .unwrap();
    click(&mut ui, "Apply Graph");
    text(
        &ui.frame(vec![]),
        "Graph changed. Restore the original or cancel.",
    );
    assert_eq!(base(&ui.app.state).machine.states.len(), 3);
    ui.app.state.undo().unwrap();
    if visible_text(&ui.frame(vec![]), "Reconnect Draft").is_some() {
        click(&mut ui, "Reconnect Draft");
    }
    let path = project.0.join("Resources/Fox.bin");
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, []).unwrap();
    click(&mut ui, "Apply Graph");
    text(
        &ui.frame(vec![]),
        "Cannot verify model clips. Check the files and retry.",
    );
    assert!(!ui.app.state.is_dirty());
    std::fs::write(path, bytes).unwrap();
    click(&mut ui, "Apply Graph");
    assert_eq!(base(&ui.app.state).machine.states.len(), 4);
    assert!(visible_text(&ui.frame(vec![]), "Graph draft").is_none());
}

#[test]
fn graph_edit_waits_for_unfinished_names() {
    let project = fox_project();
    let mut ui = start(&project);
    for label in ["Add State", "Parameters", "Parameter name"] {
        click(&mut ui, label);
    }
    ui.frame(vec![super::egui::Event::Paste("跳跃".into())]);
    click(&mut ui, "Apply Graph");
    assert!(!ui.app.state.is_dirty(), "未确认的参数名会随草稿丢失");
    click(&mut ui, "Add Parameter");
    click(&mut ui, "Parameters");
    click(&mut ui, "State 4");
    ui.frame(vec![super::egui::Event::Paste("Jump".into())]);
    click(&mut ui, "Idle");
    click(&mut ui, "Apply Graph");
    assert!(!ui.app.state.is_dirty(), "切换节点会丢弃未确认的名字");
    click(&mut ui, "Rename");
    click(&mut ui, "Apply Graph");
    let s = base(&ui.app.state);
    assert!(s.parameters.contains_key("跳跃"));
    assert!(s.machine.states[3].name.contains("Jump"));
}

#[test]
fn graph_edit_creates_a_component_and_relinks_renamed_states() {
    let project = fox_project();
    let mut ui = start(&project);
    click(&mut ui, "Cancel Graph");
    ui.app
        .state
        .remove_component(FOX, AnimationState::ID.0)
        .unwrap();
    for name in [
        "Edit Graph",
        "Add State",
        "Add State",
        "Add Edge",
        "Apply Graph",
    ] {
        click(&mut ui, name);
    }
    let graph = &base(&ui.app.state).machine;
    assert_eq!(graph.initial, "State 1");
    assert_eq!(graph.transitions[0].to, "State 1");
    ui.app.state.undo().unwrap();
    let w = ui.app.state.world();
    assert!(w.get::<AnimationState>(w.key(FOX).unwrap()).is_none());
    ui.app.state.redo().unwrap();
    for label in ["Edit Graph", "State 1", "State 1"] {
        click(&mut ui, label);
    }
    ui.frame(vec![super::egui::Event::Paste("休止".into())]);
    click(&mut ui, "Rename");
    click(&mut ui, "Apply Graph");
    let graph = &base(&ui.app.state).machine;
    assert!(graph.initial.contains("休止"));
    assert_eq!(graph.initial, graph.transitions[0].to);
    assert_eq!(graph.initial, graph.states[0].name);
}

#[test]
fn graph_edit_invalid_targets_and_duplicate_states_block_writes() {
    let project = fox_project();
    let mut ui = start(&project);
    click(&mut ui, "Cancel Graph");
    let valid = base(&ui.app.state).clone();
    for (case, hint) in [
        (
            0,
            "Choose existing states for both ends of every transition.",
        ),
        (1, "Use a unique, nonempty state name."),
        (2, "Choose a unique model clip for each state."),
    ] {
        let mut invalid = valid.clone();
        match case {
            0 => invalid.machine.transitions[0].to = "Missing".into(),
            1 => invalid.machine.states[1].name = "Idle".into(),
            _ => invalid.machine.states[1].clip = "Missing".into(),
        }
        ui.app
            .state
            .edit_field(
                FOX,
                AnimationState::ID.0,
                "machine",
                invalid.get_field("machine").unwrap(),
            )
            .unwrap();
        click(&mut ui, "Edit Graph");
        click(&mut ui, "Add State");
        text(&ui.frame(vec![]), hint);
        click(&mut ui, "Apply Graph");
        assert_eq!(base(&ui.app.state), &invalid);
        click(&mut ui, "Cancel Graph");
        ui.app.state.undo().unwrap();
        assert_eq!(base(&ui.app.state), &valid);
    }
}

#[test]
#[ignore = "真实 GPU 与 XGC_WINDOWS_OUTPUT"]
fn graph_edit_apply_at_three_sizes() {
    use crate::app::hierarchy_tests::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    use xgc_world::AnimationLayers;
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let project = fox_project();
        let mut state = EditorState::open(&project.0).unwrap();
        state.select(Some(FOX));
        let initial = base(&state).clone();
        let mut app = super::EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |label: &str| out.join(format!("{label}-{w}.png"));
        for label in ["Window", "Animator", "Edit Graph", "#1"] {
            press(w, &mut frame, &mut app, label, None);
        }
        press(w, &mut frame, &mut app, "Below", Some(&shot("condition")));
        press(w, &mut frame, &mut app, "Dock Right", None);
        press(w, &mut frame, &mut app, "Add State", Some(&shot("right")));
        press(w, &mut frame, &mut app, "Add Edge", Some(&shot("node")));
        let (routed, _) = frame(&mut app, vec![], Some(&shot("extra")));
        assert!(
            (text(&routed, "Zoom Out").y - text(&routed, "Frame All").y).abs() < 2.,
            "{w} 缩放工具被拆开"
        );
        assert!(
            (text(&routed, "#5").x - text(&routed, "Walk").x).abs() >= 88.,
            "{w} 跨节点的转场被中间状态遮挡"
        );
        press(w, &mut frame, &mut app, "Earlier", None);
        press(w, &mut frame, &mut app, "Cancel Graph", None);
        assert_eq!(base(&app.state), &initial);
        for label in ["upper", "Edit Graph", "#1", "Below"] {
            press(w, &mut frame, &mut app, label, None);
        }
        press(w, &mut frame, &mut app, "Apply Graph", Some(&shot("layer")));
        assert_eq!(base(&app.state), &initial);
        assert!(app.state.is_dirty());
        app.state.save().unwrap();
        let mut state = EditorState::open(&project.0).unwrap();
        state.play(Default::default()).unwrap();
        state.pause();
        state.step().unwrap();
        let key = state.world().key(FOX).unwrap();
        let layer = &state.world().get::<AnimationLayers>(key).unwrap().layers[0];
        assert_eq!(layer.mask, ["b_Spine01_02"]);
        assert_eq!(layer.state, "Survey");
        assert_eq!(base(&state).state, "Idle");
    }
}
