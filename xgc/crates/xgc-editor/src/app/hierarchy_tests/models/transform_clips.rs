//! 变换剪辑保存为独立资产。真实项目和播放副本应使用相同的关键帧。
use super::{click, text, EditorState, EntityId, HierarchyUi};
use crate::scratch::Scratch;
use xgc_world::{Animator, Component, GlobalTransform, MeshRenderer, Transform, Value, World};

mod bind;
mod conflict;

fn project() -> (Scratch, EntityId) {
    let tmp = Scratch::new();
    let root = tmp.0.join("Test");
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Animator::default(),
    ));
    xgc_store::ProjectSession::create(&root, "Stage", &world, &[]).unwrap();
    (tmp, world.entity(key).unwrap())
}

#[test]
fn transform_clip_play_applies_the_asset_and_clamps_the_last_key() {
    let (tmp, id) = project();
    let root = tmp.0.join("Test");
    let file = root.join("Lift.anim.ron");
    let mut state = EditorState::open(&root).unwrap();
    state
        .edit_field(
            id,
            Animator::ID.0,
            "transform_clip",
            Value::String("Lift.anim.ron".into()),
        )
        .unwrap();
    state
        .edit_field(id, Animator::ID.0, "looping", Value::Bool(false))
        .unwrap();
    state.save().unwrap();
    assert!(state.play(Default::default()).is_err());
    std::fs::write(&file, "broken").unwrap();
    assert!(state.play(Default::default()).is_err());
    std::fs::write(&file,r#"(name:"Lift",duration:1.0,translation:[(time:0.0,value:(0.0,0.0,0.0)),(time:1.0,value:(0.0,4.0,0.0))])"#).unwrap();
    let mut state = EditorState::open(&root).unwrap();
    let before = state.world().world_data();
    state.play(Default::default()).unwrap();
    state.pause();
    for step in 1..=90 {
        state.step().unwrap();
        let world = state.world();
        let key = world.key(id).unwrap();
        let y = world.get::<Transform>(key).unwrap().position[1];
        assert_eq!(world.get::<Animator>(key).unwrap().duration, 1.);
        assert!(
            (y - ((step as f32) / 60.).min(1.) * 4.).abs() < 1e-4,
            "{step}: {y}"
        );
        assert_eq!(y, world.get::<GlobalTransform>(key).unwrap().position[1]);
    }
    state.stop();
    assert_eq!(before, state.world().world_data());
}

#[test]
fn transform_clip_window_begins_an_explicit_recording() {
    let (tmp, id) = project();
    let mut state = EditorState::open(tmp.0.join("Test")).unwrap();
    state.select(Some(id));
    let mut ui = HierarchyUi::with_state(state, 1280);
    for label in ["Window", "Animation", "New Transform Clip"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Record Key");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn transform_clip_stale_target_and_occupied_name_keep_the_draft() {
    let (tmp, id) = project();
    let root = tmp.0.join("Test");
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(id));
    let mut ui = HierarchyUi::with_state(state, 1280);
    let file = root.join("Lift.anim.ron");
    std::fs::write(&file, b"original").unwrap();
    for label in [
        "Window",
        "Animation",
        "New Transform Clip",
        "Record Key",
        "Clip name",
    ] {
        click(&mut ui, label);
    }
    ui.frame(vec![eframe::egui::Event::Text("Lift".into())]);
    click(&mut ui, "Create and Bind");
    text(
        &ui.frame(vec![]),
        "File already exists. Choose another name.",
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"original");
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Hide");
    ui.app.state.select(None);
    click(&mut ui, "Clip draft");
    text(&ui.frame(vec![]), "Return to Object");
    click(&mut ui, "Return to Object");
    ui.app
        .state
        .edit_field(id, Animator::ID.0, "speed", Value::F64(2.))
        .unwrap();
    click(&mut ui, "Create and Bind");
    text(
        &ui.frame(vec![]),
        "Target changed. Check the original Animator or cancel.",
    );
    assert!(ui.app.windows.pending_change().is_some());
    click(&mut ui, "Cancel Clip");
    assert!(ui.app.windows.pending_change().is_none());
}

#[test]
#[ignore = "真实 GPU 与 XGC_WINDOWS_OUTPUT"]
fn transform_clip_record_save_reopen_and_play_at_three_sizes() {
    use crate::app::hierarchy_tests::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (tmp, id) = project();
        let root = tmp.0.join("Test");
        let mut state = EditorState::open(&root).unwrap();
        state.select(Some(id));
        let mut app = super::EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |s: &str| out.join(format!("{s}-{w}.png"));
        for label in ["Window", "Animation", "New Transform Clip", "Clip name"] {
            press(w, &mut frame, &mut app, label, None);
        }
        frame(
            &mut app,
            vec![eframe::egui::Event::Text("Lift".into())],
            None,
        );
        for label in ["Record Key", "End"] {
            press(w, &mut frame, &mut app, label, None);
        }
        app.state
            .edit_field(id, Transform::ID.0, "position", Value::Vec3([0., 2., 0.]))
            .unwrap();
        press(w, &mut frame, &mut app, "Record Key", None);
        press(w, &mut frame, &mut app, "Undo Key", Some(&shot("record")));
        text(&frame(&mut app, vec![], None).0, "1 key");
        press(w, &mut frame, &mut app, "Redo Key", None);
        press(w, &mut frame, &mut app, "Dock Right", None);
        press(w, &mut frame, &mut app, "Edit Values", Some(&shot("side")));
        frame(&mut app, vec![], None);
        let (fields, _) = frame(&mut app, vec![], None);
        let rotation = text(&fields, "Rotation XYZW");
        let scale = text(&fields, "Scale");
        assert!(
            scale.y > rotation.y + 15. && (scale.x - rotation.x).abs() < 50.,
            "{w} 侧栏缩放标签必须与三个值在同一行，旋转 {rotation:?} 缩放 {scale:?}"
        );
        press(w, &mut frame, &mut app, "Apply Key", Some(&shot("values")));
        press(w, &mut frame, &mut app, "Create and Bind", None);
        assert!(app.windows.pending_change().is_none());
        let file = root.join("Lift.anim.ron");
        let data = std::fs::read(&file).unwrap();
        let bound = |s: &EditorState| {
            s.world()
                .get::<Animator>(s.world().key(id).unwrap())
                .unwrap()
                .transform_clip
                .clone()
        };
        assert_eq!(bound(&app.state), "Lift.anim.ron");
        app.state.undo().unwrap();
        assert_eq!(bound(&app.state), "");
        assert_eq!(std::fs::read(&file).unwrap(), data);
        app.state.redo().unwrap();
        app.state.save().unwrap();
        app.state = EditorState::open(&root).unwrap();
        app.state.select(Some(id));
        let before = app.state.world().world_data();
        press(
            w,
            &mut frame,
            &mut app,
            "Edit Clip Copy",
            Some(&shot("saved")),
        );
        text(&frame(&mut app, vec![], None).0, "2 keys");
        press(w, &mut frame, &mut app, "Cancel Clip", None);
        app.state.play(Default::default()).unwrap();
        app.state.pause();
        for _ in 0..30 {
            app.state.step().unwrap();
        }
        let world = app.state.world();
        let y = world
            .get::<Transform>(world.key(id).unwrap())
            .unwrap()
            .position[1];
        assert!((y - 1.).abs() < 1e-5);
        frame(&mut app, vec![], None);
        press(w, &mut frame, &mut app, "Stop", Some(&shot("played")));
        assert_eq!(before, app.state.world().world_data());
        assert_eq!(std::fs::read(file).unwrap(), data);
    }
}

#[test]
#[ignore = "用同一批生成的 XGC_PLAYER 和旁边的 xgc 编译临时项目"]
fn transform_clip_package_matches_the_source_project() {
    use std::{path::PathBuf, process::Command};
    let player = PathBuf::from(std::env::var_os("XGC_PLAYER").unwrap());
    let cli = player.with_file_name(format!("xgc{}", std::env::consts::EXE_SUFFIX));
    let (tmp, id) = project();
    let root = tmp.0.join("Test");
    let package = tmp.0.join("Built");
    let mut state = EditorState::open(&root).unwrap();
    state
        .edit_field(
            id,
            Animator::ID.0,
            "transform_clip",
            Value::String("Lift.anim.ron".into()),
        )
        .unwrap();
    state.save().unwrap();
    std::fs::write(root.join("Lift.anim.ron"),r#"(name:"Lift",duration:1.0,translation:[(time:0.0,value:(0.0,0.0,0.0)),(time:1.0,value:(0.0,4.0,0.0))])"#).unwrap();
    let pack = Command::new(cli)
        .arg("pack")
        .arg(&root)
        .arg(&package)
        .output()
        .unwrap();
    assert!(pack.status.success(), "{pack:?}");
    state.play(Default::default()).unwrap();
    state.pause();
    for step in 1..=90 {
        state.step().unwrap();
        if ![1, 30, 60, 90].contains(&step) {
            continue;
        }
        let expected = format!("hash={:016x}", state.world().state_hash());
        for path in [&root, &package] {
            let result = Command::new(&player)
                .arg(path)
                .arg(step.to_string())
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            let line = String::from_utf8(result.stdout).unwrap();
            eprintln!("{}  {}", path.display(), line.trim());
            assert!(line.contains(&expected), "{line} vs {expected}");
        }
    }
}

#[test]
fn transform_clip_release_snaps_to_the_key_before_hover() {
    use crate::app::{clip_graph::graph, hierarchy_tests::gpu::pointer};
    use eframe::egui::{self, Event::PointerMoved};
    let clip = xgc_sim::AnimationClip {
        duration: 1.,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let mut time = 0.;
    let mut frame = |events| {
        let mut x = egui::Pos2::ZERO;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600., 200.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    x = ui.next_widget_position() + egui::vec2(ui.available_width() * 0.5, 40.);
                    graph(ui, &clip, &[0., 0.5, 1.], 0, &mut time);
                });
            },
        );
        (x, time)
    };
    let center = frame(vec![]).0;
    let start = center - egui::vec2(100., 0.);
    frame(vec![PointerMoved(start), pointer(start, true)]);
    frame(vec![PointerMoved(start.lerp(center, 0.5))]);
    let hit = center + egui::vec2(3., 0.);
    let (_, selected) = frame(vec![pointer(hit, false), PointerMoved(start)]);
    assert_eq!(selected, 0.5);
}
