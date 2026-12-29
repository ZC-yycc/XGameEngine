//! 通过实际工作窗口修改工具偏好并恢复，保留工程与游戏按键的独立性。
use super::{egui, key, text, unsaved::click, EditorState, HierarchyUi};
use crate::app::GizmoMode;

#[test]
fn personal_tools_shortcuts_change_only_the_scene_commands() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let before = ui.app.state.world().world_data();
    for label in ["Preferences", "Shortcuts", "E", "B"] {
        click(&mut ui, label);
    }
    ui.frame(vec![]);
    ui.frame(vec![key(egui::Key::E)]);
    assert_eq!(ui.app.gizmo_mode, GizmoMode::Translate);
    ui.frame(vec![key(egui::Key::B)]);
    assert_eq!(ui.app.gizmo_mode, GizmoMode::Rotate);
    click(&mut ui, "Search settings");
    ui.frame(vec![key(egui::Key::R), egui::Event::Text("rotate".into())]);
    assert_eq!(ui.app.gizmo_mode, GizmoMode::Rotate);
    assert_eq!(before, ui.app.state.world().world_data());
}

#[test]
fn personal_tools_saved_increment_snaps_the_handle_after_reopening() {
    let folder = crate::scratch::Scratch::new();
    let path = folder.0.join("tools.json");
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    ui.app.enable_tools(path.clone());
    click(&mut ui, "Preferences");
    click(&mut ui, "Scene View");
    let field = ui
        .frame(vec![])
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.pos.y > 420. && t.galley.text() == "0.50 m" => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        })
        .unwrap();
    ui.frame(vec![egui::Event::PointerMoved(field)]);
    ui.click(field);
    ui.frame(vec![]);
    ui.frame(vec![
        egui::Event::Text("0.75".into()),
        key(egui::Key::Enter),
    ]);
    click(&mut ui, "Save Tools");
    let mut reopened = HierarchyUi::with_state(EditorState::demo(), 1280);
    reopened.app.enable_tools(path);
    text(&reopened.frame(vec![]), "0.75 m");
    let position = crate::app::gizmo_tests::drag_translation(reopened.app, [0.2, 0.4, 0.13]);
    assert_eq!(position, [0.75, 0.4, 0.13]);
}

#[test]
fn personal_tools_navigation_and_session_actions_are_visible() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    click(&mut ui, "Preferences");
    click(&mut ui, "Navigation");
    let out = ui.frame(vec![]);
    for item in [
        "Orbit speed",
        "Pan speed",
        "Zoom speed",
        "Invert Y",
        "Save Tools",
        "Revert",
        "Defaults",
    ] {
        text(&out, item);
    }
}

#[test]
fn personal_tools_save_reset_revert_and_retry_are_local() {
    use crate::{app::first_frame_tests::static_project, scratch::Scratch};
    use std::fs;
    let project = static_project();
    let manifest = project.0.join("project.xgc");
    let before = fs::read(&manifest).unwrap();
    let personal = Scratch::new();
    let path = personal.0.join("tools.json");
    let open = || {
        let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
        ui.app.enable_tools(path.clone());
        ui
    };
    let mut ui = open();
    assert!(!path.exists());
    for label in [
        "Preferences",
        "Scene View",
        "Enable snapping",
        "Navigation",
        "Invert Y",
        "Shortcuts",
        "E",
        "B",
        "Save Tools",
    ] {
        click(&mut ui, label);
    }
    assert!(!ui.app.tools.snap);
    assert!(ui.app.tools.invert_y);
    let saved = ui.app.tools.clone();
    let mut reopened = open();
    assert_eq!(reopened.app.tools, saved);
    reopened.frame(vec![key(egui::Key::B)]);
    assert_eq!(reopened.app.gizmo_mode, GizmoMode::Rotate);
    click(&mut ui, "Defaults");
    assert_eq!(ui.app.tools, Default::default());
    assert_eq!(open().app.tools, saved);
    click(&mut ui, "Revert");
    assert_eq!(ui.app.tools, saved);

    let bytes = fs::read(&path).unwrap();
    let mut data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    data["keys"][0] = serde_json::json!("B");
    fs::write(&path, data.to_string()).unwrap();
    click(&mut ui, "Revert");
    assert_eq!(ui.app.tools, saved);
    assert_eq!(open().app.tools, Default::default());
    assert!(ui.app.status.as_deref().unwrap().contains("Invalid"));
    fs::rename(&path, personal.0.join("invalid")).unwrap();
    fs::create_dir(&path).unwrap();
    click(&mut ui, "Save Tools");
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap()
        .starts_with("Could not save"));
    assert_eq!(ui.app.tools, saved);
    fs::remove_dir(&path).unwrap();
    click(&mut ui, "Save Tools");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(before, fs::read(manifest).unwrap());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn personal_tools_at_three_widths() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let personal = crate::scratch::Scratch::new();
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let state = EditorState::load(&root, false).unwrap();
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        app.enable_tools(personal.0.join(format!("tools-{width}.json")));
        for (label, stage) in [
            ("Preferences", None),
            ("Scene View", None),
            ("Navigation", Some("snap")),
            ("Invert Y", None),
            ("Shortcuts", Some("navigation")),
            ("E", None),
            ("B", Some("keys")),
            ("Dock Right", None),
            ("Save Tools", Some("side")),
            ("Revert", Some("saved")),
        ] {
            let file = stage.map(|s| out.join(format!("{s}-{width}.png")));
            press(width, &mut frame, &mut app, label, file.as_deref());
        }
        assert_eq!(app.tools.keys[1], 'B');
        assert!(app.tools.invert_y);
        assert_eq!(before, app.state.world().world_data());
    }
}
