//! 世界灯光没有实体 ID。验证第十盏有效灯、优先级、未保存评审和实际着色的关系。
use super::{text, unsaved::click, EditorState, HierarchyUi};
use xgc_world::{LightKind, SceneEnvironment, SceneLight};

fn setup() -> crate::scratch::Scratch {
    let tmp = crate::app::first_frame_tests::static_project();
    let path = tmp.0.join("showcase.json");
    let mut data = xgc_store::load_world(&path).unwrap();
    let mut env = SceneEnvironment {
        ambient: [0.02; 3],
        lights: vec![SceneLight {
            intensity: 0.16,
            casts_shadow: false,
            ..Default::default()
        }],
    };
    for i in 1..=9 {
        env.lights.push(SceneLight {
            name: format!("Lamp {i}"),
            kind: LightKind::Point,
            position: [1., 4., 6.],
            range: 36.,
            color: if i == 9 {
                [1., 0., 0.]
            } else {
                [0.1, 0.24, 0.48]
            },
            intensity: if i == 9 { 1.3 } else { 0.07 },
            casts_shadow: false,
            ..Default::default()
        });
    }
    data.environment = env;
    xgc_store::save_world(&path, &data).unwrap();
    tmp
}

#[test]
fn light_slots_play_copy_is_read_only() {
    let tmp = setup();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.app.state.play(Default::default()).unwrap();
    for label in ["Window", "Lighting"] {
        click(&mut ui, label);
    }
    let screen = ui.frame(vec![]);
    text(&screen, "Play copy   Read only");
    text(&screen, "Over limit");
    for shape in &screen.shapes {
        if let eframe::egui::Shape::Text(s) = &shape.shape {
            assert!(!matches!(
                s.galley.text(),
                "Edit Lighting" | "Make First" | "Add Point"
            ));
        }
    }
}

#[test]
fn light_slots_cancel_new_light_retains_the_previous_target() {
    let tmp = setup();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    for label in [
        "Window",
        "Lighting",
        "Add Point",
        "Cancel Lighting",
        "Edit Lighting",
    ] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Lamp 9");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn light_slots_change_priority_undo_and_save() {
    let tmp = setup();
    let state = EditorState::open(&tmp.0).unwrap();
    let original = state.world().environment().clone();
    let mut ui = HierarchyUi::with_state(state, 1280);
    for name in ["Window", "Lighting"] {
        click(&mut ui, name);
    }
    let screen = ui.frame(vec![]);
    text(&screen, "Over limit");
    text(&screen, "Lamp 9");
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Make First");
    let lights = || {
        xgc_render::view_lights(ui.app.state.world().environment())
            .map(|l| l.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(lights()[0], "Lamp 9");
    assert!(!lights().contains(&"Lamp 8".to_owned()));
    assert!(ui.app.state.is_dirty());
    ui.app.state.undo().unwrap();
    assert_eq!(ui.app.state.world().environment(), &original);
    ui.app.state.redo().unwrap();
    ui.app.state.save().unwrap();
    let reloaded = EditorState::open(&tmp.0).unwrap();
    assert_eq!(
        ui.app.state.world().environment(),
        reloaded.world().environment()
    );
}

#[test]
fn light_slots_scene_changes_never_hides_an_environment_conflict() {
    let tmp = setup();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let mut local = state.world().environment().clone();
    local.lights[9].intensity = 0.3;
    state.world.set_environment(local);
    let path = state.path().unwrap().to_owned();
    let mut data = xgc_store::load_world(&path).unwrap();
    data.environment.lights[9].intensity = 0.4;
    xgc_store::save_world(&path, &data).unwrap();
    let mut ui = HierarchyUi::with_state(state, 1280);
    for name in ["Window", "Scene Changes"] {
        click(&mut ui, name);
    }
    let screen = ui.frame(vec![]);
    text(&screen, "1 conflict");
    text(&screen, "Conflict   Scene   Lighting");
    assert!(ui.app.state.save().is_err());
    assert_eq!(ui.app.state.world().environment().lights[9].intensity, 0.3);
    click(&mut ui, "Show Lighting");
    text(&ui.frame(vec![]), "Light slots   9 / 9");
    assert_eq!(ui.app.state.world().environment().lights[9].intensity, 0.3);
}

#[test]
fn light_slots_remove_needs_apply_and_supports_undo() {
    let tmp = setup();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let original = ui.app.state.world().environment().clone();
    for label in [
        "Window",
        "Lighting",
        "Edit Lighting",
        "Remove Light",
        "Cancel Lighting",
    ] {
        click(&mut ui, label);
    }
    assert_eq!(ui.app.state.world().environment(), &original);
    assert!(!ui.app.state.is_dirty());
    for label in ["Edit Lighting", "Remove Light", "Apply Lighting"] {
        click(&mut ui, label);
    }
    assert_eq!(
        ui.app.state.world().environment().lights,
        original.lights[..9]
    );
    ui.app.state.undo().unwrap();
    assert_eq!(ui.app.state.world().environment(), &original);
}

#[test]
fn light_slots_draft_blocks_unrelated_edits_and_survives_hide() {
    let tmp = setup();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    for label in [
        "Window",
        "Lighting",
        "Make First",
        "Add Point",
        "Hide",
        "Light draft",
    ] {
        click(&mut ui, label);
    }
    ui.app.state.undo().unwrap();
    click(&mut ui, "Apply Lighting");
    text(
        &ui.frame(vec![]),
        "Lighting changed. Restore the original or cancel.",
    );
    assert_eq!(ui.app.state.world().environment().lights.len(), 10);
    ui.app.state.redo().unwrap();
    click(&mut ui, "Apply Lighting");
    assert_eq!(ui.app.state.world().environment().lights.len(), 11);
    ui.app.state.undo().unwrap();
    assert_eq!(ui.app.state.world().environment().lights.len(), 10);
}

#[test]
#[ignore = "真实 GPU 与 XGC_WINDOWS_OUTPUT"]
fn light_slots_pixels_confirm_the_cutoff_at_three_sizes() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = setup();
        let mut app = EditorApp::new(EditorState::open(&tmp.0).unwrap(), Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |label: &str| out.join(format!("{label}-{w}.png"));
        let pixels = |app: &EditorApp<'_>| {
            let vp = app.viewport.as_ref().unwrap();
            vp.context
                .read_texture_rgba8(&vp.texture, vp.size[0], vp.size[1])
                .unwrap()
        };
        press(w, &mut frame, &mut app, "Window", None);
        press(w, &mut frame, &mut app, "Lighting", Some(&shot("menu")));
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("overflow")));
        let baseline = pixels(&app);
        let original = app.state.world().environment().clone();
        let changed = |image: &Vec<u8>| {
            assert_eq!(image.len(), baseline.len());
            baseline
                .chunks_exact(4)
                .zip(image.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count()
        };
        for i in 0..10 {
            let mut env = original.clone();
            env.lights[i].intensity = 0.;
            // 对前九盏单独对照时把候补灯移出，以免混入另一盏灯的贡献。
            env.lights.truncate(9);
            app.state.world.set_environment(env);
            frame(&mut app, vec![], None);
            let count = changed(&pixels(&app));
            eprintln!("{w} light {} changed {count}", i + 1);
            if i < 9 {
                assert!(count > 10);
            } else {
                assert_eq!(count, 0);
            }
        }
        app.state.world.set_environment(original.clone());
        press(w, &mut frame, &mut app, "Make First", None);
        frame(&mut app, vec![], Some(&shot("priority")));
        assert_eq!(app.state.world().environment().lights[0].name, "Lamp 9");
        let diff = changed(&pixels(&app));
        eprintln!("{w} priority changed {diff}");
        assert!(diff > 100);
        app.state.undo().unwrap();
        frame(&mut app, vec![], None);
        assert_eq!(changed(&pixels(&app)), 0);
        press(w, &mut frame, &mut app, "Dock Right", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Edit Lighting",
            Some(&shot("side")),
        );
        press(
            w,
            &mut frame,
            &mut app,
            "Cancel Lighting",
            Some(&shot("edit")),
        );
        press(w, &mut frame, &mut app, "Close", None);
        press(w, &mut frame, &mut app, "Window", None);
        press(w, &mut frame, &mut app, "Lighting", None);
        assert_eq!(app.state.world().environment(), &original);
        assert!(!app.state.is_dirty());
    }
}
#[test]
fn light_check_open_from_scene_and_return_without_editing_lights() {
    let tmp = setup();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    for label in ["View", "Lighting", "Check Camera"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Camera Check");
    click(&mut ui, "Back to Lights");
    text(&ui.frame(vec![]), "Lamp 9");
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
#[ignore = "真实 GPU 和 XGC_WINDOWS_OUTPUT。逐槽读回，真实鼠标反向拖动同一选区。"]
fn light_check_camera_pair_and_mouse_area_at_three_widths() {
    use super::{
        egui,
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let measured = |screen: &egui::FullOutput| {
        let line = screen
            .shapes
            .iter()
            .find_map(|item| {
                let egui::Shape::Text(label) = &item.shape else {
                    return None;
                };
                label.galley.text().strip_prefix("Changed   ")
            })
            .expect("未显示差异像素");
        let (a, b) = line.split_once(" / ").unwrap();
        (
            a.parse::<usize>().unwrap(),
            b.trim_end_matches(" px").parse::<usize>().unwrap(),
        )
    };
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = setup();
        let mut app = EditorApp::new(EditorState::open(&tmp.0).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "View", None);
        press(w, &mut frame, &mut app, "Lighting", Some(&shot("view")));
        press(w, &mut frame, &mut app, "Check Camera", None);
        let view = frame(&mut app, vec![], Some(&shot("excluded"))).0;
        text(&view, "Without light #10");
        assert_eq!(measured(&view), (0, 512 * 288));
        press(w, &mut frame, &mut app, "Previous Light", None);
        let view = frame(&mut app, vec![], Some(&shot("included"))).0;
        text(&view, "Without light #9");
        let result = measured(&view);
        eprintln!("{w} camera slot 9 {result:?}");
        assert!(result.0 > 0);
        let rect = view
            .shapes
            .iter()
            .find_map(|item| {
                let r = item.shape.visual_bounding_rect();
                (matches!(item.shape, egui::Shape::Mesh(_) | egui::Shape::Rect(_))
                    && r.width() > 140.
                    && (r.aspect_ratio() - 16. / 9.).abs() < 0.01)
                    .then_some(r)
            })
            .expect("找不到取景图");
        let a = rect.min + rect.size() * 0.8;
        let b = rect.min + rect.size() * 0.2;
        for events in [
            vec![egui::Event::PointerMoved(a)],
            vec![pointer(a, true)],
            vec![egui::Event::PointerMoved(a.lerp(b, 0.7))],
            vec![pointer(b, false), egui::Event::PointerMoved(a)],
        ] {
            frame(&mut app, events, None);
        }
        let view = frame(&mut app, vec![], Some(&shot("area"))).0;
        let cropped = measured(&view);
        eprintln!("{w} camera crop {cropped:?}");
        assert_eq!(cropped, (result.0, 53592));
        press(w, &mut frame, &mut app, "Highlight Changes", None);
        let mask = frame(&mut app, vec![], Some(&shot("mask"))).0;
        text(&mask, "Changed pixels");
        if w == 1280 {
            text(&mask, "Without light #9");
        }
        assert_eq!(measured(&mask), cropped);
        press(w, &mut frame, &mut app, "Highlight Changes", None);
        press(w, &mut frame, &mut app, "Next Light", None);
        assert_eq!(measured(&frame(&mut app, vec![], None).0), (0, cropped.1));
        press(w, &mut frame, &mut app, "Reset Area", None);
        for i in (1..=9).rev() {
            press(w, &mut frame, &mut app, "Previous Light", None);
            let measured = measured(&frame(&mut app, vec![], None).0);
            assert!(
                measured.0 > 0 && measured.1 == 512 * 288,
                "{w} slot {i}: {measured:?}"
            );
        }
        press(w, &mut frame, &mut app, "Dock Right", None);
        press(w, &mut frame, &mut app, "Maximize", Some(&shot("side")));
        press(
            w,
            &mut frame,
            &mut app,
            "Back to Lights",
            Some(&shot("max")),
        );
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

#[test]
#[ignore = "真实 GPU 与临时工程，切换未启用的相机，修复非法裁剪面"]
fn light_check_inactive_camera_and_invalid_lens_do_not_change_game_selection() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use xgc_world::{Camera, GlobalTransform, Transform};
    let tmp = setup();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let (active, mut camera, pose) = state.world().active_camera().unwrap();
    camera.active = false;
    camera.near = -1.;
    let t = Transform {
        position: pose.position,
        ..Default::default()
    };
    let other = state.world.spawn((
        super::name("Aux"),
        camera,
        t,
        GlobalTransform::from_local(&t),
    ));
    let id = state.world.entity(other).unwrap();
    let mut app = EditorApp::new(state, Default::default());
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    for label in ["View", "Lighting", "Check Camera"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    press(
        1280,
        &mut frame,
        &mut app,
        &format!("Game camera   #{active}"),
        None,
    );
    press(1280, &mut frame, &mut app, &format!("#{id}   Aux"), None);
    text(
        &frame(&mut app, vec![], None).0,
        "Near plane must be positive",
    );
    app.state.world.get_mut::<Camera>(other).unwrap().near = 0.1;
    press(1280, &mut frame, &mut app, "Capture Again", None);
    text(&frame(&mut app, vec![], None).0, "Without light #10");
    assert_eq!(app.state.world().active_camera().unwrap().0, active);
    assert!(!app.state.world().get::<Camera>(other).unwrap().active);
    assert!(!app.state.can_undo());
}
