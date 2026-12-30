//! 通过实际工作区按钮和键鼠事件检查窗口可见性、并排布局与草稿归属。
use super::{click, egui, enter, fs, static_project, text, EditorState, HierarchyUi};

#[test]
fn workspace_layout_presets_and_reset_keep_pending_order() {
    let project = static_project();
    let manifest = project.0.join("project.xgc");
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1440);
    let before = fs::read(&manifest).unwrap();
    click(&mut ui, "Scenes");
    click(&mut ui, "Include");
    click(&mut ui, "Window");
    click(&mut ui, "Debug Layout");
    let out = ui.frame(vec![]);
    text(&out, "Perspective");
    text(&out, "Game");
    text(&out, "Search logs");
    click(&mut ui, "Window");
    click(&mut ui, "Reset Layout");
    let out = ui.frame(vec![]);
    assert!(super::visible_text(&out, "Game").is_none());
    click(&mut ui, "Scenes");
    text(&ui.frame(vec![]), "Exclude");
    assert!(ui.app.windows.pending_order());
    click(&mut ui, "Cancel");
    assert_eq!(before, fs::read(manifest).unwrap());
}

#[test]
fn workspace_layout_preferences_have_a_personal_save_action() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    click(&mut ui, "Preferences");
    click(&mut ui, "Layout");
    text(&ui.frame(vec![]), "Save Layout");
    text(&ui.frame(vec![]), "Restore Layout");
    text(&ui.frame(vec![]), "Reset Layout");
}

#[test]
fn workspace_layout_survives_restart_and_falls_back_on_small_screens() {
    use egui::containers::panel::PanelState;
    let project = static_project();
    let config = super::Scratch::new();
    let path = config.0.join("personal/layout.json");
    let open = |width| {
        let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), width);
        ui.app.enable_layouts(path.clone());
        ui.frame(vec![]);
        ui
    };
    let mut ui = open(1920);
    for label in [
        "Window",
        "Game",
        "Preferences",
        "Dock Right",
        "Layout",
        "Save Layout",
    ] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Layout saved on this device");
    let stored = fs::read_to_string(&path).unwrap();
    assert!(!stored.contains(&*project.0.file_name().unwrap().to_string_lossy()));
    let width = |ui: &HierarchyUi<'_>| {
        PanelState::load(&ui.ctx, egui::Id::new("xgc-hierarchy"))
            .unwrap()
            .size()
            .x
    };
    let mut reopened = open(1280);
    let out = reopened.frame(vec![]);
    text(&out, "Dock Bottom");
    text(&out, "Game");
    assert_eq!(width(&ui), width(&reopened));
    click(&mut reopened, "Window");
    click(&mut reopened, "Reset Layout");
    reopened.frame(vec![]);
    assert!(width(&reopened) < width(&ui));
    assert_eq!(fs::read_to_string(&path).unwrap(), stored);
    click(&mut reopened, "Window");
    click(&mut reopened, "Restore Layout");
    text(&reopened.frame(vec![]), "Dock Bottom");
    assert_eq!(width(&ui), width(&reopened));
    let mut small = open(960);
    let out = small.frame(vec![]);
    text(&out, "Editor Preferences");
    text(&out, "Hide");
    assert!(width(&small) <= 960. * 0.28 + 1.);
    assert_eq!(fs::read_to_string(path).unwrap(), stored);
}

#[test]
fn workspace_layout_failed_read_or_write_preserves_live_windows_and_can_retry() {
    let config = super::Scratch::new();
    let path = config.0.join("layout.json");
    let mut ui = super::blank();
    ui.app.enable_layouts(path.clone());
    let command = |ui: &mut HierarchyUi<'_>, action| {
        click(ui, "Window");
        click(ui, action);
        ui.frame(vec![])
    };
    text(
        &command(&mut ui, "Restore Layout"),
        "No saved layout. Use Save Layout first.",
    );
    command(&mut ui, "Debug Layout");
    command(&mut ui, "Save Layout");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    data["fraction"] = serde_json::json!(9);
    for bad in [data.to_string(), "{".into(), " ".repeat(8193)] {
        fs::write(&path, &bad).unwrap();
        let out = command(&mut ui, "Restore Layout");
        text(&out, "Invalid layout. Use Save Layout to replace it.");
        text(&out, "Game");
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        let mut startup = super::blank();
        startup.app.enable_layouts(path.clone());
        let out = startup.frame(vec![]);
        assert!(super::visible_text(&out, "Game").is_none());
        text(&out, "Invalid layout. Use Save Layout to replace it.");
    }
    fs::rename(&path, config.0.join("bad")).unwrap();
    fs::create_dir(&path).unwrap();
    command(&mut ui, "Save Layout");
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap()
        .starts_with("Could not save layout"));
    fs::remove_dir(&path).unwrap();
    text(
        &command(&mut ui, "Save Layout"),
        "Layout saved on this device",
    );
    text(
        &command(&mut ui, "Reset Layout"),
        "Default layout. Save Layout to keep it.",
    );
    text(&command(&mut ui, "Restore Layout"), "Game");
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn workspace_layout_debug_and_preferences_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let config = super::Scratch::new();
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let state = EditorState::load(&root, false).unwrap();
        let mut app = EditorApp::new(state, Default::default());
        app.enable_layouts(config.0.join(format!("{width}.json")));
        let before = app.state.world().world_data();
        for label in [
            "Window",
            "Debug Layout",
            "Window",
            "Save Layout",
            "Window",
            "Reset Layout",
            "Window",
            "Restore Layout",
        ] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, scene) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("debug-{width}.png"))),
        );
        let game = app.game.image.unwrap();
        assert!(
            scene.height() > 110. && game.height() > 110. && scene.bottom() < game.top(),
            "{scene:?} {game:?}"
        );
        text(&screen, "Search logs");
        for label in ["Preferences", "Layout"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("layout-{width}.png"))),
        );
        text(&screen, "Restore Layout");
        assert_eq!(before, app.state.world().world_data());
    }
}

#[test]
fn game_window_opens_beside_the_edit_view_without_starting_play() {
    let project = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Window");
    click(&mut ui, "Game");
    let output = ui.frame(vec![]);
    assert!(text(&output, "Perspective").y < text(&output, "Game").y);
    let jump = text(&output, "Tabs").y - text(&output, "Game").y;
    assert!(jump.abs() < 2., "停靠控件换行 {jump} px");
    assert!(!ui.app.state.is_playing());
    assert!(ui.app.prompt.is_none());
    assert_eq!(before, ui.app.state.world().world_data());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn game_window_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let state = EditorState::load(&root, false).unwrap();
        let mut app = EditorApp::new(state, Default::default());
        app.state.select(Some(xgc_base::EntityId::from_raw(16)));
        let before = app.state.world().world_data();
        for label in ["Window", "Game"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("dual-{width}.png"))),
        );
        let views: Vec<_> = screen
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Mesh(m) if matches!(m.texture_id, egui::TextureId::User(_)) => {
                    Some((m.texture_id, m.calc_bounds().intersect(s.clip_rect)))
                }
                _ => None,
            })
            .collect();
        assert_eq!(views.len(), 2, "{views:?}");
        assert_ne!(views[0].0, views[1].0);
        assert!(views
            .iter()
            .all(|(_, r)| r.width() > 200. && r.height() > 110.));
        assert!(!views[0].1.intersects(views[1].1));
        let offset = views[1].1.center().x - views[0].1.center().x;
        assert!(offset.abs() < 1., "Game 偏离场景列中心 {offset} px");
        assert_eq!(app.state.world().world_data(), before);
    }
}

#[test]
fn docked_windows_keep_scene_interactive_and_protect_pending_order() {
    let project = static_project();
    let manifest = project.0.join("project.xgc");
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    click(&mut ui, "Preferences");
    assert!(
        ui.app.prompt.is_none(),
        "Preferences must not capture the scene"
    );
    click(&mut ui, "Entity");
    assert!(ui.app.state.is_dirty());
    click(&mut ui, "Undo");
    // 创建实体会合法地领取工程 ID。此后核对设置流程没有写入清单。
    let original = fs::read(&manifest).unwrap();
    click(&mut ui, "Scene View");
    let snap = ui.app.tools.snap;
    click(&mut ui, "Enable snapping");
    assert_ne!(ui.app.tools.snap, snap);
    click(&mut ui, "Window");
    click(&mut ui, "Project Settings");
    text(&ui.frame(vec![]), "Project name");
    click(&mut ui, "Dock Right");
    click(&mut ui, "Open Scene List");
    assert!(ui.app.prompt.is_none());
    click(&mut ui, "Include");
    click(&mut ui, "Editor Preferences");
    text(&ui.frame(vec![]), "Enable snapping");
    click(&mut ui, "Dock Bottom");
    click(&mut ui, "Scenes");
    text(&ui.frame(vec![]), "Exclude");
    let close = super::super::unsaved::request_close(&mut ui);
    assert!(close.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::CancelClose));
    click(&mut ui, "Project");
    assert!(ui.app.prompt.is_none());
    text(&ui.frame(vec![]), "Exclude");
    #[cfg(windows)]
    {
        click(&mut ui, "Export Game");
        text(&ui.frame(vec![]), "Save or cancel Scene List changes first");
        click(&mut ui, "Open Scene List");
    }
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(manifest).unwrap(), original);
}

#[cfg(windows)]
#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT，只读复核工作区"]
fn docked_windows_at_three_widths() {
    use super::super::{
        gpu::{frames, press},
        EditorApp,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let mut frame = frames(width);
        let state = EditorState::load(&root, false).unwrap();
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        for (label, stage) in [
            ("Preferences", None),
            ("Scene View", Some("general")),
            ("Window", Some("snap")),
            ("Project Settings", None),
            ("Dock Right", Some("project")),
            ("Graphics", Some("right")),
            ("Export Game", Some("graphics")),
            ("Open Scene List", Some("build")),
            ("Dock Bottom", Some("order-right")),
            ("New scene name (optional)", Some("order")),
        ] {
            let file = stage.map(|s| out.join(format!("dock-{s}-{width}.png")));
            press(width, &mut frame, &mut app, label, file.as_deref());
            assert!(app.prompt.is_none());
        }
        frame(&mut app, vec![egui::Event::Text("草稿 scene".into())], None);
        press(width, &mut frame, &mut app, "Build Profiles", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Open Scene List",
            Some(&out.join(format!("dock-pending-{width}.png"))),
        );
        let (screen, rect) = frame(&mut app, vec![], None);
        assert!(rect.width() > 350. && rect.height() > 160.);
        text(&screen, "草稿 scene");
        press(width, &mut frame, &mut app, "Cancel", None);
        for action in [
            "Editor Preferences",
            "Dock Right",
            "Content Browser",
            "Play Log",
        ] {
            press(width, &mut frame, &mut app, action, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("dock-split-{width}.png"))),
        );
        assert!(text(&screen, "Audio").x < text(&screen, "Search logs").x);
        text(&screen, "Enable snapping");
        assert!(!app.state.is_dirty() && !app.state.can_undo());
        assert_eq!(app.state.world().world_data(), before);
    }
}

#[test]
fn docked_windows_align_project_values_and_find_graphics_in_the_side_dock() {
    let project = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    click(&mut ui, "Window");
    click(&mut ui, "Project Settings");
    click(&mut ui, "Dock Right");
    let out = ui.frame(vec![]);
    let start = |label: &str| {
        out.shapes
            .iter()
            .find_map(|item| match &item.shape {
                egui::Shape::Text(s) if s.galley.text() == label && s.pos.x > 770. => Some(s.pos.x),
                _ => None,
            })
            .unwrap()
    };
    assert!((start("首帧") - start("showcase.json")).abs() < 1.);
    click(&mut ui, "Search settings");
    enter(&mut ui, "exposure");
    text(&ui.frame(vec![]), "Tone mapping");
    click(&mut ui, "Show Inspector");
    click(&mut ui, "Window");
    click(&mut ui, "Project Settings");
    text(&ui.frame(vec![]), "Exposure");
}

#[test]
fn docked_windows_leave_room_for_assets_and_log_at_all_three_widths() {
    for width in [1280, 1440, 1920] {
        let project = static_project();
        let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), width);
        click(&mut ui, "Preferences");
        click(&mut ui, "Dock Right");
        click(&mut ui, "Content Browser");
        let out = ui.frame(vec![]);
        assert!(text(&out, "Audio").x < text(&out, "Editor Preferences").x);
        click(&mut ui, "Play Log");
        let out = ui.frame(vec![]);
        assert!(text(&out, "Audio").x < text(&out, "Search logs").x);
        text(&out, "Play has not started");
        text(&out, "Language");
        click(&mut ui, "Search assets");
        enter(&mut ui, "unmatched");
        click(&mut ui, "Search logs");
        enter(&mut ui, "entry");
        let out = ui.frame(vec![]);
        text(&out, "unmatched");
        text(&out, "entry");
        click(&mut ui, "Play Log");
        text(&ui.frame(vec![]), "unmatched");
    }
}
