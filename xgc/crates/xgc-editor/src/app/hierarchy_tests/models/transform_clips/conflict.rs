//! 局部剪辑与模型动作不能共用同一播放时钟，反向编辑也必须检查。
use super::{
    bind::LIFT, click, project, text, Animator, Component, EditorState, EntityId, HierarchyUi,
    Transform, Value,
};
use eframe::egui;
use xgc_world::{AnimationState, Command};

fn bound() -> (crate::scratch::Scratch, EditorState, EntityId) {
    let (tmp, id) = project();
    let root = tmp.0.join("Test");
    std::fs::write(root.join("Lift.anim.ron"), LIFT).unwrap();
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(id));
    let commands =
        crate::resource_ops::clips::commands(&state, id, Some(("Lift.anim.ron", 1.))).unwrap();
    state
        .apply_edit_plan(&state.world().plan(commands))
        .unwrap();
    state.save().unwrap();
    (tmp, state, id)
}

fn set(id: EntityId, field: &str, value: &str) -> Command {
    Command::SetField {
        entity: id,
        component: Animator::ID,
        field: field.into(),
        value: Value::String(value.into()),
    }
}

#[test]
fn clip_conflict_after_binding_does_not_break_saved_scene() {
    let (tmp, state, id) = bound();
    let mut ui = HierarchyUi::with_state(state, 1280);
    ui.app.field_query = "animation.animator.clip".into();
    ui.frame(vec![]);
    let out = ui.frame(vec![]);
    let pos = egui::pos2(1175., text(&out, "clip").y);
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    ui.click(pos);
    ui.frame(vec![egui::Event::Text("run".into())]);
    click(&mut ui, "Save");
    let state = &mut ui.app.state;
    let raw = state
        .world()
        .get::<Animator>(state.world().key(id).unwrap())
        .unwrap()
        .clip
        .clone();
    let mut reopened = EditorState::open(tmp.0.join("Test")).unwrap();
    let play = reopened.play(Default::default());
    assert!(
        raw.is_empty() && play.is_ok(),
        "绑定后的模型名 {raw:?}，保存后播放 {play:?}"
    );
}

#[test]
fn clip_conflict_invalidating_edits_keep_undo_redo_and_selection() {
    for action in ["clip", "root_motion", "machine", "remove"] {
        let (_tmp, mut state, id) = bound();
        state
            .edit_field(id, Animator::ID.0, "speed", Value::F64(2.))
            .unwrap();
        state.undo().unwrap();
        let old = state.world().world_data();
        let result = match action {
            "machine" => state.add_component(id, AnimationState::NAME),
            "remove" => state.remove_component(id, Transform::ID.0),
            _ => state.edit_field(id, Animator::ID.0, action, Value::String("run".into())),
        };
        assert!(result.is_err(), "{action} 改坏局部剪辑");
        assert!(state.world().world_data() == old && !state.is_dirty() && state.can_redo());
        assert_eq!(state.selected(), Some(id));
        state.redo().unwrap();
        state.play(Default::default()).unwrap();
    }
}

#[test]
fn clip_conflict_check_final_transaction_and_reject_whole_group() {
    let (_tmp, mut state, id) = bound();
    let old = state.world().world_data();
    let speed = Command::SetField {
        entity: id,
        component: Animator::ID,
        field: "speed".into(),
        value: Value::F64(3.),
    };
    let invalid = state.world().plan(vec![speed, set(id, "clip", "run")]);
    assert!(state.apply_edit_plan(&invalid).is_err());
    assert!(state.world().world_data() == old);
    let valid = state
        .world()
        .plan(vec![set(id, "clip", "run"), set(id, "transform_clip", "")]);
    state.apply_edit_plan(&valid).unwrap();
    state.undo().unwrap();
    assert!(state.world().world_data() == old);
}

#[test]
#[ignore = "真实 GPU 与 XGC_WINDOWS_OUTPUT"]
fn clip_conflict_detach_and_undo_at_three_widths() {
    use crate::app::hierarchy_tests::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (tmp, state, id) = bound();
        let baseline = state.world().world_data();
        let mut app = super::super::EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |name: &str| root.join(format!("conflict-{name}-{w}.png"));
        press(w, &mut frame, &mut app, "Search properties", None);
        frame(&mut app, vec![egui::Event::Text("clip".into())], None);
        let out = frame(&mut app, vec![], None).0;
        text(&out, "Model clip and root motion locked");
        text(&out, "Lift.anim.ron");
        press(
            w,
            &mut frame,
            &mut app,
            "Clear Transform Clip",
            Some(&shot("locked")),
        );
        let a = app
            .state
            .world()
            .get::<Animator>(app.state.world().key(id).unwrap())
            .unwrap();
        assert!(a.transform_clip.is_empty() && a.duration == 0.);
        press(w, &mut frame, &mut app, "Undo", Some(&shot("clear")));
        assert!(app.state.world().world_data() == baseline && !app.state.is_dirty());
        app.state.play(Default::default()).unwrap();
        app.state.pause();
        app.state.step().unwrap();
        press(w, &mut frame, &mut app, "Stop", Some(&shot("play")));
        frame(&mut app, vec![], None);
        let out = frame(&mut app, vec![], Some(&shot("restore"))).0;
        text(&out, "Clear Transform Clip");
        assert!(app.state.world().world_data() == baseline && app.state.selected() == Some(id));
        assert_eq!(
            std::fs::read_to_string(tmp.0.join("Test/Lift.anim.ron")).unwrap(),
            LIFT
        );
    }
}

#[test]
fn clip_conflict_repair_legacy_input_reopen_and_undo() {
    let (tmp, mut state, id) = bound();
    let world = state.world_mut().unwrap();
    let key = world.key(id).unwrap();
    world.get_mut::<Animator>(key).unwrap().clip = "run".into();
    state.save().unwrap();
    let root = tmp.0.join("Test");
    let mut broken = EditorState::open(&root).unwrap();
    broken.select(Some(id));
    assert!(broken.play(Default::default()).is_err());
    let mut ui = HierarchyUi::with_state(broken, 1280);
    ui.app.field_query = "root_motion".into();
    click(&mut ui, "Clear Transform Clip");
    click(&mut ui, "Undo");
    assert!(ui.app.state.play(Default::default()).is_err());
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    let mut saved = EditorState::open(&root).unwrap();
    let animator = saved
        .world()
        .get::<Animator>(saved.world().key(id).unwrap())
        .unwrap();
    assert!(animator.transform_clip.is_empty() && animator.clip == "run");
    saved.play(Default::default()).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("Lift.anim.ron")).unwrap(),
        LIFT
    );
}
