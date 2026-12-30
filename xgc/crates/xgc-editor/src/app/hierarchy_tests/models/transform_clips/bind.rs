//! 未确认的路径不能直接写入 Animator，剪辑载入、时钟复位和撤销属于同一条编辑。
use super::{
    click, project, text, Animator, Component, EditorState, HierarchyUi, Transform, Value,
};
use eframe::egui;
use std::fs;

pub(super) const LIFT: &str = r#"(name:"Lift",duration:1.0,translation:[(time:0.0,value:(0.0,0.0,0.0)),(time:1.0,value:(0.0,4.0,0.0))])"#;

#[test]
fn transform_field_unchecked_text_cannot_break_play() {
    let (tmp, id) = project();
    let root = tmp.0.join("Test");
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(id));
    let mut ui = HierarchyUi::with_state(state, 1280);
    click(&mut ui, "Search properties");
    ui.frame(vec![egui::Event::Text("clip".into())]);
    ui.frame(vec![]);
    let baseline = ui.frame(vec![]);
    let pos = crate::app::hierarchy_tests::visible_text(&baseline, "Select Clip")
        .unwrap_or_else(|| egui::pos2(1175., text(&baseline, "transform_clip").y));
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    ui.click(pos);
    ui.frame(vec![egui::Event::Text("missing".into())]);
    let state = &mut ui.app.state;
    let a = state
        .world()
        .get::<Animator>(state.world().key(id).unwrap())
        .unwrap();
    let raw = a.transform_clip.clone();
    state.save().unwrap();
    let mut reopened = EditorState::open(&root).unwrap();
    let play = reopened.play(Default::default());
    assert!(
        play.is_ok() && raw.is_empty() && !state.can_undo(),
        "未确认输入 {raw:?} 保存后 Play {play:?}"
    );
}

#[test]
fn transform_field_revalidate_clip_bind_play_undo_and_clear() {
    let (tmp, id) = project();
    let root = tmp.0.join("Test");
    let file = root.join("Lift.anim.ron");
    fs::write(&file, LIFT).unwrap();
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(id));
    state
        .edit_field(id, Animator::ID.0, "time", Value::F64(0.75))
        .unwrap();
    state
        .edit_field(id, Animator::ID.0, "duration", Value::F64(4.))
        .unwrap();
    state.save().unwrap();
    let old = state.world().world_data();
    let mut ui = HierarchyUi::with_state(state, 1280);
    ui.app.field_query = "transform_clip".into();
    click(&mut ui, "Select Clip");
    click(&mut ui, "Lift.anim.ron");
    fs::write(&file, LIFT.replace("4.0", "8.0")).unwrap();
    click(&mut ui, "Apply Clip");
    assert!(!ui.app.state.is_dirty());
    text(
        &ui.frame(vec![]),
        "Clip changed. Refresh and select it again.",
    );
    fs::write(&file, LIFT).unwrap();
    click(&mut ui, "Refresh");
    click(&mut ui, "Apply Clip");
    let read = |state: &EditorState| {
        let w = state.world();
        let a = w.get::<Animator>(w.key(id).unwrap()).unwrap();
        (a.transform_clip.clone(), a.time, a.duration)
    };
    assert_eq!(read(&ui.app.state), ("Lift.anim.ron".into(), 0., 1.));
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == old);
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    let mut reopened = EditorState::open(&root).unwrap();
    reopened.play(Default::default()).unwrap();
    reopened.pause();
    for _ in 0..30 {
        reopened.step().unwrap();
    }
    let w = reopened.world();
    let y = w.get::<Transform>(w.key(id).unwrap()).unwrap().position[1];
    assert!((y - 2.).abs() < 1e-4);
    reopened.stop();
    click(&mut ui, "Lift.anim.ron");
    click(&mut ui, "Clear Reference");
    assert_eq!(read(&ui.app.state), (String::new(), 0., 0.));
    click(&mut ui, "Undo");
    assert_eq!(read(&ui.app.state), read(&reopened));
    assert_eq!(fs::read_to_string(file).unwrap(), LIFT);
}

#[test]
fn transform_field_recorded_file_is_indexed_and_locatable_without_manual_refresh() {
    let (tmp, id) = project();
    let mut state = EditorState::open(tmp.0.join("Test")).unwrap();
    state.select(Some(id));
    let mut ui = HierarchyUi::with_state(state, 1280);
    ui.app.field_query = "transform_clip".into();
    for label in [
        "Open Animation",
        "New Transform Clip",
        "Record Key",
        "Clip name",
    ] {
        click(&mut ui, label);
    }
    ui.frame(vec![egui::Event::Text("Lift".into())]);
    click(&mut ui, "Create and Bind");
    click(&mut ui, "Close");
    let out = ui.frame(vec![]);
    let pos = text(&out, "Lift.anim.ron");
    assert!(pos.x > 950.);
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    for _ in 0..2 {
        ui.button(pos, true);
        ui.button(pos, false);
    }
    ui.frame(vec![]);
    assert_eq!(ui.app.selected_asset.as_deref(), Some("Lift.anim.ron"));
    assert_eq!(ui.app.state.selected(), Some(id));
}

#[test]
fn transform_field_mixed_clip_requires_compatible_targets_and_repair_can_clear() {
    use crate::resource_ops::Binding;
    use xgc_world::{AnimationState, GlobalTransform, World};
    for incompatible in [true, false] {
        let tmp = crate::scratch::Scratch::new();
        let root = tmp.0.join("Group");
        let mut world = World::new();
        let mut make = |extra| {
            let a = Animator {
                base_position: [2., 3., 4.],
                base_scale: [2.; 3],
                time: 2.,
                duration: 3.,
                ..Default::default()
            };
            let k = if extra {
                world.spawn((
                    Transform::default(),
                    GlobalTransform::default(),
                    a,
                    AnimationState::default(),
                ))
            } else {
                world.spawn((Transform::default(), GlobalTransform::default(), a))
            };
            world.entity(k).unwrap()
        };
        let ids = [make(false), make(incompatible)];
        xgc_store::ProjectSession::create(&root, "Group", &world, &[]).unwrap();
        fs::write(root.join("Lift.anim.ron"), LIFT).unwrap();
        let mut state = EditorState::open(&root).unwrap();
        state.select_many(ids.to_vec());
        let before = state.world().world_data();
        let mut ui = HierarchyUi::with_state(state, 1280);
        click(&mut ui, "Search common properties");
        ui.frame(vec![egui::Event::Text("transform_clip".into())]);
        for label in ["Clip", "Select Clip", "Lift.anim.ron", "Apply Clip"] {
            click(&mut ui, label);
        }
        if incompatible {
            assert!(!ui.app.state.is_dirty());
            text(&ui.frame(vec![]), "Apply Clip");
            click(&mut ui, "Cancel");
        } else {
            for id in ids {
                let w = ui.app.state.world();
                let a = w.get::<Animator>(w.key(id).unwrap()).unwrap();
                assert_eq!(
                    (a.transform_clip.as_str(), a.time, a.duration),
                    ("Lift.anim.ron", 0., 1.)
                );
                assert_eq!(a.base_position, [0.; 3]);
                assert_eq!(a.base_scale, [1.; 3]);
            }
            click(&mut ui, "Undo");
        }
        assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
        let id = ids[1];
        ui.app.state.select(Some(id));
        ui.app.field_query = "transform_clip".into();
        // 模拟打开外部损坏的文件，不使用已经会拒绝制造冲突的编辑命令。
        let world = ui.app.state.world_mut().unwrap();
        let key = world.key(id).unwrap();
        world.get_mut::<Animator>(key).unwrap().transform_clip = "gone.anim.ron".into();
        click(&mut ui, "Broken reference");
        click(&mut ui, "Clear Reference");
        assert_eq!(Binding::Clip.current(&ui.app.state, id), Some(""));
    }
}

#[test]
#[ignore = "真实 GPU 与 XGC_WINDOWS_OUTPUT"]
fn transform_field_three_widths() {
    use crate::app::hierarchy_tests::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |s: &str| out.join(format!("clip-{s}-{w}.png"));
        let (tmp, id) = project();
        let root = tmp.0.join("Test");
        fs::write(root.join("Lift.anim.ron"), LIFT).unwrap();
        fs::write(root.join("Bad.anim.ron"), "broken").unwrap();
        let mut state = EditorState::open(&root).unwrap();
        state.select(Some(id));
        let original = state.world().world_data();
        let mut app = super::super::EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        press(w, &mut frame, &mut app, "Search properties", None);
        frame(
            &mut app,
            vec![egui::Event::Text("transform_clip".into())],
            None,
        );
        press(w, &mut frame, &mut app, "Select Clip", Some(&shot("field")));
        press(w, &mut frame, &mut app, "Bad.anim.ron", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Clip",
            Some(&shot("invalid")),
        );
        assert!(!app.state.can_undo());
        press(w, &mut frame, &mut app, "Lift.anim.ron", None);
        press(w, &mut frame, &mut app, "Next Key", Some(&shot("preview")));
        let screen = frame(&mut app, vec![], Some(&shot("key"))).0;
        text(&screen, "0.000   4.000   0.000");
        assert!(app.state.world().world_data() == original);
        press(w, &mut frame, &mut app, "Apply Clip", None);
        press(w, &mut frame, &mut app, "Save", Some(&shot("bound")));
        app.state = EditorState::open(&root).unwrap();
        app.state.select(Some(id));
        let saved = app.state.world().world_data();
        app.state.play(Default::default()).unwrap();
        app.state.pause();
        for _ in 0..30 {
            app.state.step().unwrap();
        }
        let world = app.state.world();
        assert!(
            (world
                .get::<Transform>(world.key(id).unwrap())
                .unwrap()
                .position[1]
                - 2.)
                .abs()
                < 1e-4
        );
        press(w, &mut frame, &mut app, "Stop", Some(&shot("play")));
        assert!(app.state.world().world_data() == saved);
        assert_eq!(
            fs::read_to_string(root.join("Lift.anim.ron")).unwrap(),
            LIFT
        );
    }
}
