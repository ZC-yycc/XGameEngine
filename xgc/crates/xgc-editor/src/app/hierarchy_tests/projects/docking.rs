//! 真实拖动和窗口按钮覆盖双停靠区，先验证草稿属于页签而不是停靠位置。
use super::{
    click, egui, enter, fs, static_project, text, visible_text, EditorState, HierarchyUi, Scratch,
};

fn drag(ui: &mut HierarchyUi<'_>, from: &str, to: &str, after: bool) {
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    let origin = text(&screen, from);
    let end = text(&screen, to) + egui::vec2(if after { 15. } else { -15. }, 0.);
    ui.frame(vec![egui::Event::PointerMoved(origin)]);
    ui.button(origin, true);
    for i in 1..=6 {
        ui.frame(vec![egui::Event::PointerMoved(
            origin + (end - origin) * (i as f32 / 6.),
        )]);
    }
    ui.button(end, false);
    ui.frame(vec![]);
}

#[test]
fn independent_tabs_keep_both_editors_visible_without_losing_a_draft() {
    let project = static_project();
    let file = project.0.join("project.xgc");
    let before = fs::read(&file).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1440);
    for label in ["Preferences", "Scenes", "New scene name (optional)"] {
        click(&mut ui, label);
    }
    enter(&mut ui, "第六关");
    click(&mut ui, "Dock Right");
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Language").x < text(&screen, "第六关").x);
    text(&screen, "Perspective");
    click(&mut ui, "Show Inspector");
    text(&ui.frame(vec![]), "Inspector");
    click(&mut ui, "Scene List draft");
    let screen = ui.frame(vec![]);
    text(&screen, "Language");
    text(&screen, "第六关");
    drag(&mut ui, "Scene List", "Editor Preferences", false);
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Scene List").x < text(&screen, "Editor Preferences").x);
    text(&screen, "Inspector");
    text(&screen, "第六关");
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn independent_tabs_drag_reorders_and_survives_a_restart_and_a_narrow_window() {
    let project = static_project();
    let tmp = Scratch::new();
    let path = tmp.0.join("layout.json");
    let open = |width| {
        let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), width);
        ui.app.enable_layouts(path.clone());
        ui.frame(vec![]);
        ui
    };
    let mut ui = open(1920);
    for label in ["Preferences", "Scenes", "Window", "Project Settings"] {
        click(&mut ui, label);
    }
    drag(&mut ui, "Project Settings", "Editor Preferences", false);
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Project Settings").x < text(&screen, "Editor Preferences").x);
    click(&mut ui, "Scene List");
    click(&mut ui, "Dock Right");
    for label in ["Window", "Save Layout"] {
        click(&mut ui, label);
    }
    ui.frame(vec![]);
    let mut ui = open(960);
    let screen = ui.frame(vec![]);
    for label in [
        "Project Settings",
        "Editor Preferences",
        "Scene List",
        "Hide",
    ] {
        text(&screen, label);
    }
    assert!(visible_text(&screen, "Dock Bottom").is_none());
    ui.width = 1920;
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Project Settings").x < text(&screen, "Editor Preferences").x);
    assert!(text(&screen, "Scene List").x > 1000.);
    text(&screen, "Build order");
    let mut reopened = open(1440);
    let screen = reopened.frame(vec![]);
    text(&screen, "Dock Bottom");
    text(&screen, "Dock Right");
    drag(&mut reopened, "Editor Preferences", "Scene List", true);
    let screen = reopened.frame(vec![]);
    assert!(text(&screen, "Editor Preferences").x > text(&screen, "Scene List").x);
    text(&screen, "Project name");
    text(&screen, "Language");
}

#[test]
fn independent_tabs_maximize_restores_the_actual_selection_and_search() {
    let project = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    let id = ui.app.state.entities()[0].id;
    ui.app.state.select(Some(id));
    for label in ["Window", "Project Settings", "Search settings"] {
        click(&mut ui, label);
    }
    enter(&mut ui, "exposure");
    click(&mut ui, "Maximize");
    let screen = ui.frame(vec![]);
    for label in ["Restore", "Play", "Exposure", "exposure"] {
        text(&screen, label);
    }
    for label in ["Hierarchy", "Perspective", "Inspector"] {
        assert!(visible_text(&screen, label).is_none(), "{label}");
    }
    click(&mut ui, "Restore");
    let screen = ui.frame(vec![]);
    for label in ["Hierarchy", "Perspective", "Exposure", "exposure"] {
        text(&screen, label);
    }
    assert_eq!(ui.app.state.selected(), Some(id));
    assert!(!ui.app.state.is_dirty());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn independent_tabs_at_three_widths_and_no_extra_simulation_while_maximized() {
    use super::super::gpu::{frames_at, press};
    use crate::app::EditorApp;
    use std::{
        cell::Cell,
        path::PathBuf,
        time::{Duration, Instant},
    };
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let config = Scratch::new();
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        app.enable_layouts(config.0.join(format!("layout-{width}.json")));
        let before = app.state.world().world_data();
        for (label, stage) in [
            ("Preferences", None),
            ("Layout", None),
            ("Scenes", None),
            ("Dock Right", Some("tabs")),
            ("Maximize", Some("split")),
            ("Restore", Some("max")),
            ("Show Inspector", Some("restored")),
            ("Window", Some("right-hidden")),
            ("Scene List", None),
            ("Dock Bottom", Some("reopen")),
            ("Editor Preferences", Some("together")),
            ("Window", None),
            ("Columns Layout", None),
            ("Search logs", Some("columns")),
        ] {
            let file = stage.map(|s| out.join(format!("{s}-{width}.png")));
            press(width, &mut frame, &mut app, label, file.as_deref());
        }
        assert_eq!(before, app.state.world().world_data());
        assert!(!app.state.is_dirty());
    }

    let project = static_project();
    xgc_store::save_world(
        &project.0.join("showcase.json"),
        &EditorState::demo().world().world_data(),
    )
    .unwrap();
    let mut app = EditorApp::new(EditorState::open(&project.0).unwrap(), Default::default());
    let now = Cell::new(Instant::now());
    let mut frame = frames_at(1280, 720, || now.get());
    for label in ["Preferences", "Maximize", "Play"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    frame(&mut app, vec![], None);
    let start = app.state.play_log.step;
    now.set(now.get() + Duration::from_secs_f32(1. / 60.));
    frame(&mut app, vec![], None);
    assert_eq!(app.state.play_log.step, start + 1);
    assert!(app.game.image.is_none() && !app.game.focused);
    press(1280, &mut frame, &mut app, "Pause", None);
    press(
        1280,
        &mut frame,
        &mut app,
        "Step",
        Some(&out.join("paused-max.png")),
    );
    assert_eq!(app.state.play_log.step, start + 2);
    press(1280, &mut frame, &mut app, "Stop", None);
    press(1280, &mut frame, &mut app, "Restore", None);
    let (screen, rect) = frame(&mut app, vec![], None);
    text(&screen, "Perspective");
    assert!(rect.is_positive() && !app.state.is_playing() && !app.state.is_dirty());
}

#[test]
fn independent_tabs_columns_layout_has_four_live_columns_and_recovers_when_resized() {
    let project = static_project();
    let tmp = Scratch::new();
    let file = tmp.0.join("layout.json");
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1920);
    ui.app.enable_layouts(file.clone());
    click(&mut ui, "Window");
    click(&mut ui, "Columns Layout");
    let verify = |out: &egui::FullOutput| {
        let scene = text(out, "Perspective");
        let tree = text(out, "Search objects");
        let assets = text(out, "Search assets");
        let inspector = text(out, "Inspector");
        let log = text(out, "Search logs");
        assert!(scene.x < tree.x && tree.x < assets.x && assets.x < inspector.x);
        assert!(log.y > tree.y && log.x > scene.x && log.x < assets.x);
        assert!(text(out, "Game").y > scene.y);
        text(out, "All sources");
        text(out, "Errors (0)");
        text(out, "Info (0)");
        text(out, "Clear");
        text(out, "Audio");
    };
    verify(&ui.frame(vec![]));
    click(&mut ui, "Window");
    click(&mut ui, "Save Layout");
    ui.frame(vec![]);
    let mut reopened = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    reopened.app.enable_layouts(file);
    let narrow = reopened.frame(vec![]);
    assert!(text(&narrow, "Hierarchy").x < text(&narrow, "Perspective").x);
    reopened.width = 1920;
    reopened.frame(vec![]);
    verify(&reopened.frame(vec![]));
    click(&mut reopened, "Search logs");
    enter(&mut reopened, "My log");
    click(&mut reopened, "Search assets");
    enter(&mut reopened, "All assets");
    click(&mut reopened, "Preferences");
    click(&mut reopened, "Hide");
    let out = reopened.frame(vec![]);
    text(&out, "My log");
    text(&out, "All assets");
}

#[test]
fn independent_tabs_shift_space_over_the_right_panel_restores_without_reordering() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    for label in ["Preferences", "Scenes", "Dock Right", "Preferences"] {
        click(&mut ui, label);
    }
    let pos = text(&ui.frame(vec![]), "Build order");
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    let mut shortcut = super::super::key(egui::Key::Space);
    if let egui::Event::Key { modifiers, .. } = &mut shortcut {
        *modifiers = egui::Modifiers::SHIFT;
    }
    ui.input(egui::RawInput {
        modifiers: egui::Modifiers::SHIFT,
        events: vec![shortcut],
        ..Default::default()
    });
    let out = ui.frame(vec![]);
    text(&out, "Restore");
    text(&out, "Build order");
    assert!(visible_text(&out, "Language").is_none());
    ui.frame(vec![super::super::key(egui::Key::Escape)]);
    let out = ui.frame(vec![]);
    assert!(text(&out, "Language").x < text(&out, "Build order").x);
    assert!(!ui.app.state.is_dirty());
}
