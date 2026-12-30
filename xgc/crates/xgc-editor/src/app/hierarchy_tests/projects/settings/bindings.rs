//! 工程默认按键只写作者明确指定的新文件，确认后另行保存清单。
use super::{click, edit, enter, fs, load_project, static_project, text, EditorState, HierarchyUi};
use xgc_sim::{InputState, KeyCode, PadAxis, PadButton, PadState};

#[test]
fn input_author_adds_and_assigns_a_map_without_overwriting_an_existing_file() {
    let project = static_project();
    let manifest = project.0.join("project.xgc");
    let before = fs::read(&manifest).unwrap();
    let old = project.0.join("busy.ron");
    fs::write(&old, b"other work").unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    edit(&mut ui);
    for label in ["Input", "New Map", "Action or axis name"] {
        click(&mut ui, label);
    }
    enter(&mut ui, "Jump");
    click(&mut ui, "Add Action");
    click(&mut ui, "Add Binding");
    for label in ["Keyboard", "Gamepad", "Add Binding", "New file name"] {
        click(&mut ui, label);
    }
    enter(&mut ui, "busy");
    click(&mut ui, "Create Map File");
    text(
        &ui.frame(vec![]),
        "File already exists. Choose another name.",
    );
    assert_eq!(fs::read(&old).unwrap(), b"other work");
    assert_eq!(fs::read(&manifest).unwrap(), before);
    assert!(ui.app.windows.pending_change().is_some());
    click(&mut ui, "busy");
    ui.frame(vec![super::egui::Event::Key {
        key: super::egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: super::egui::Modifiers::COMMAND,
    }]);
    enter(&mut ui, "Controls");
    click(&mut ui, "Create Map File");
    let created = project.0.join("Controls.ron");
    assert!(created.is_file());
    assert_eq!(fs::read(&manifest).unwrap(), before);
    click(&mut ui, "Save Project Settings");
    assert_eq!(
        load_project(&manifest).unwrap().input.as_deref(),
        Some("Controls.ron")
    );
    let mut reopened = EditorState::open(&project.0).unwrap();
    reopened.play(Default::default()).unwrap();
    let map = reopened.input_map().unwrap();
    let mut state = InputState::default();
    state.keys.insert(KeyCode::Space);
    assert!(map.action_down("Jump", &state));
    state.keys.clear();
    let mut pad = PadState::default();
    pad.set_button(PadButton::South, true);
    state.pad = Some(pad);
    assert!(map.action_down("Jump", &state));
}

#[test]
fn input_author_contexts_can_separate_the_same_key_in_two_modes() {
    let project = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    edit(&mut ui);
    for label in ["Input", "New Map", "Action or axis name"] {
        click(&mut ui, label);
    }
    enter(&mut ui, "Jump");
    for label in [
        "Add Action",
        "Add Binding",
        "Always",
        "Gameplay",
        "Action or axis name",
    ] {
        click(&mut ui, label);
    }
    enter(&mut ui, "Resume");
    for label in ["Add Action", "Add Binding"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Shared with Action   Jump");
    for label in ["Always", "Paused Menu", "New file name"] {
        click(&mut ui, label);
    }
    enter(&mut ui, "Modes");
    click(&mut ui, "Create Map File");
    click(&mut ui, "Save Project Settings");
    let source = fs::read_to_string(project.0.join("Modes.ron")).unwrap();
    assert!(source.contains("Gameplay") && source.contains("PausedMenu"));
}

#[test]
fn input_author_new_axis_works_after_project_reload() {
    let project = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1440);
    edit(&mut ui);
    for label in ["Input", "New Map", "Action or axis name"] {
        click(&mut ui, label);
    }
    enter(&mut ui, "Move");
    for label in [
        "Add Axis",
        "Keyboard",
        "Analog",
        "Add Binding",
        "New file name",
    ] {
        click(&mut ui, label);
    }
    enter(&mut ui, "axis");
    click(&mut ui, "Create Map File");
    click(&mut ui, "Save Project Settings");
    let mut reopened = EditorState::open(&project.0).unwrap();
    reopened.play(Default::default()).unwrap();
    let mut pad = PadState::default();
    pad.set_axis(PadAxis::LeftX, i16::MIN).unwrap();
    let state = InputState {
        pad: Some(pad),
        ..Default::default()
    };
    assert_eq!(
        reopened.input_map().unwrap().axis_value("Move", &state),
        -1.
    );
}

#[test]
fn input_author_preserves_a_copy_across_conflicts_and_freshness_checks() {
    let project = static_project();
    let before = fs::read(project.0.join("project.xgc")).unwrap();
    let source = project.0.join("manual.ron");
    fs::write(
        &source,
        "// owner notes\n(actions:{\"Fire\":[Pad(South)],\"Leap\":[Pad(South)]})",
    )
    .unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1440);
    edit(&mut ui);
    click(&mut ui, "Input");
    click(&mut ui, "Input map path");
    enter(&mut ui, "manual.ron");
    for label in ["Check Bindings", "Edit Copy", "New file name"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Shared with Action   Leap");
    enter(&mut ui, "改键");
    for label in ["Discard Map", "Keep Editing", "Graphics", "Input"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "改键");
    click(&mut ui, "Save Project Settings");
    assert_eq!(before, fs::read(project.0.join("project.xgc")).unwrap());
    fs::write(&source, "// other\n(actions:{\"Fire\":[Key(KeyF)]})").unwrap();
    click(&mut ui, "Create Map File");
    assert!(!project.0.join("改键.ron").exists());
    click(&mut ui, "Keep Draft as New Map");
    click(&mut ui, "Create Map File");
    let file = project.0.join("改键.ron");
    let map = xgc_sim::InputMap::load(&file).unwrap();
    assert!(map.actions.contains_key("Leap"));
    assert!(fs::read_to_string(&source).unwrap().contains("// other"));
    fs::write(&file, "(actions:{\"Other\":[Mouse(Left)]})").unwrap();
    click(&mut ui, "Save Project Settings");
    assert_eq!(before, fs::read(project.0.join("project.xgc")).unwrap());
    click(&mut ui, "Check Bindings");
    text(&ui.frame(vec![]), "Other");
    click(&mut ui, "Save Project Settings");
    assert_eq!(
        load_project(&project.0.join("project.xgc"))
            .unwrap()
            .input
            .as_deref(),
        Some("改键.ron")
    );
}

#[test]
fn input_author_rejects_unsafe_names_and_existing_metadata() {
    let project = static_project();
    let state = EditorState::open(&project.0).unwrap();
    let session = state.project.unwrap();
    fs::write(project.0.join("orphan.ron.meta"), "owner").unwrap();
    for name in [
        "orphan",
        "orphan.ron",
        "dir/sub",
        "..",
        "project/../new",
        " trailing ",
        ".ron",
        "",
    ] {
        assert!(session.create_input_file(name, b"()").is_err(), "{name}");
    }
    assert!(!project.0.join("orphan.ron").exists());
    assert_eq!(
        fs::read_to_string(project.0.join("orphan.ron.meta")).unwrap(),
        "owner"
    );
}

#[test]
#[ignore = "需要 GPU 和 XGC_WINDOWS_OUTPUT"]
fn input_author_docked_copy_shared_button_and_save_at_three_sizes() {
    use super::super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let project = static_project();
        let mut frame = frames_at(w, h, Instant::now);
        let mut app = EditorApp::new(EditorState::open(&project.0).unwrap(), Default::default());
        let manifest = project.0.join("project.xgc");
        let before = fs::read(&manifest).unwrap();
        let shot = |name: &str| out.join(format!("{name}-{w}.png"));
        for label in [
            "Window",
            "Project Settings",
            "Edit Settings",
            "Input",
            "New Map",
            "Action or axis name",
        ] {
            press(w, &mut frame, &mut app, label, None);
        }
        frame(
            &mut app,
            vec![super::egui::Event::Text("Jump".into())],
            None,
        );
        for label in [
            "Add Action",
            "Always",
            "Gameplay",
            "Add Binding",
            "Keyboard",
            "Gamepad",
            "Add Binding",
            "New file name",
        ] {
            press(w, &mut frame, &mut app, label, None);
        }
        frame(
            &mut app,
            vec![super::egui::Event::Text("Courier".into())],
            None,
        );
        press(
            w,
            &mut frame,
            &mut app,
            "Dock Right",
            Some(&shot("bindings")),
        );
        press(
            w,
            &mut frame,
            &mut app,
            "Action or axis name",
            Some(&shot("right")),
        );
        frame(&mut app, vec![super::egui::Event::Text("Use".into())], None);
        for label in ["Add Action", "Add Binding"] {
            press(w, &mut frame, &mut app, label, None);
        }
        let (screen, _) = frame(&mut app, vec![], Some(&shot("shared")));
        text(&screen, "Shared with Action   Jump");
        press(w, &mut frame, &mut app, "Always", None);
        press(w, &mut frame, &mut app, "Paused Menu", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("separated")));
        assert!(super::super::super::visible_text(&screen, "Shared with Action   Jump").is_none());
        text(&screen, "Paused Menu");
        let south = text(&screen, "South");
        assert!(
            south.x + 90. <= w as f32,
            "{w} South 选择框右端越界 {south:?}"
        );
        press(w, &mut frame, &mut app, "Remove", None);
        press(w, &mut frame, &mut app, "South", None);
        press(w, &mut frame, &mut app, "East", None);
        press(w, &mut frame, &mut app, "Add Binding", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Create Map File",
            Some(&shot("resolved")),
        );
        assert_eq!(fs::read(&manifest).unwrap(), before);
        assert!(project.0.join("Courier.ron").exists());
        press(
            w,
            &mut frame,
            &mut app,
            "Save Project Settings",
            Some(&shot("review")),
        );
        assert_eq!(
            load_project(&manifest).unwrap().input.as_deref(),
            Some("Courier.ron")
        );
        let mut reopened = EditorState::open(&project.0).unwrap();
        reopened.play(Default::default()).unwrap();
        let mut pad = PadState::default();
        pad.set_button(PadButton::East, true);
        let state = InputState {
            pad: Some(pad),
            ..Default::default()
        };
        let map = reopened.input_map().unwrap();
        assert_eq!(map.context("Jump"), xgc_sim::InputContext::Gameplay);
        assert_eq!(map.context("Use"), xgc_sim::InputContext::PausedMenu);
        assert!(!map.action_down("Jump", &state));
        assert!(map.action_down("Use", &state));
    }
}

#[test]
#[ignore = "需要 GPU 和 XGC_WINDOWS_OUTPUT"]
fn input_author_side_dock_keeps_scene_view_clickable() {
    use super::super::super::{
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let project = static_project();
        let mut frame = frames_at(w, h, Instant::now);
        let mut app = EditorApp::new(EditorState::open(&project.0).unwrap(), Default::default());
        let id = app.state.entities()[0].id;
        app.state.select(Some(id));
        for label in ["Window", "Project Settings", "Dock Right"] {
            press(w, &mut frame, &mut app, label, None);
        }
        let (_, old) = frame(&mut app, vec![], None);
        let origin = old.left_center() - super::egui::vec2(2., 0.);
        let end = old.left_center() + super::egui::vec2(60., 0.);
        let (hover, _) = frame(
            &mut app,
            vec![super::egui::Event::PointerMoved(origin)],
            None,
        );
        eprintln!(
            "hover at {origin:?} {:?}",
            hover.platform_output.cursor_icon
        );
        frame(&mut app, vec![pointer(origin, true)], None);
        for i in 1..=6 {
            let p = origin + (end - origin) * (i as f32 / 6.);
            frame(&mut app, vec![super::egui::Event::PointerMoved(p)], None);
        }
        frame(&mut app, vec![pointer(end, false)], None);
        let (screen, area) = frame(&mut app, vec![], Some(&out.join(format!("narrow-{w}.png"))));
        assert!(
            (old.width() - area.width() - 60.).abs() < 1.,
            "{old:?} {area:?}"
        );
        let p = text(&screen, "View") + super::egui::vec2(8., 0.);
        eprintln!("Scene {} at {p:?}", area.width());
        frame(&mut app, vec![super::egui::Event::PointerMoved(p)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(p, down)], None);
        }
        let (screen, _) = frame(&mut app, vec![], Some(&out.join(format!("view-{w}.png"))));
        text(&screen, "Reset View    Home");
        assert_eq!(app.state.selected(), Some(id));
    }
}
