//! 用临时项目核对运行输入、物理过滤和内容索引读取的确实是作者确认的值。
use super::{
    click, edit, egui, enter, fs, load_project, static_project, text, EditorState, HierarchyUi,
};
use xgc_base::layer::LayerIndex;

#[test]
fn project_options_controller_monitor_is_read_only_and_can_be_closed() {
    let project = static_project();
    let path = project.0.join("project.xgc");
    let before = fs::read(&path).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    for label in ["Window", "Project Settings", "Input", "Controller Monitor"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Reload Map");
    #[cfg(windows)]
    text(
        &ui.input(egui::RawInput {
            focused: false,
            ..Default::default()
        }),
        "Focus the editor to resume sampling.",
    );
    click(&mut ui, "Stop Monitor");
    text(&ui.frame(vec![]), "Controller Monitor");
    assert!(ui.app.windows.pending_change().is_none());
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn project_options_controller_monitor_reload_replaces_stale_bindings_and_recovers() {
    let project = static_project();
    let input = project.0.join("pad.ron");
    let good = r#"(actions:{"Glide":[Pad(South)]})"#;
    fs::write(&input, good).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1440);
    edit(&mut ui);
    click(&mut ui, "Input");
    click(&mut ui, "Input map path");
    enter(&mut ui, "pad.ron");
    click(&mut ui, "Save Project Settings");
    let path = project.0.join("project.xgc");
    let saved = fs::read(&path).unwrap();
    click(&mut ui, "Controller Monitor");
    click(&mut ui, "Maximize");
    text(&ui.frame(vec![]), "Glide");
    fs::write(&input, "(").unwrap();
    click(&mut ui, "Reload Map");
    let bad = ui.frame(vec![]);
    text(
        &bad,
        "Cannot read the input map. Check its path and contents, then reload.",
    );
    assert!(super::super::super::visible_text(&bad, "Glide").is_none());
    fs::write(&input, good).unwrap();
    click(&mut ui, "Reload Map");
    text(&ui.frame(vec![]), "Glide");
    assert_eq!(fs::read(&path).unwrap(), saved);
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn project_options_controller_monitor_three_sizes() {
    use super::super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let before = fs::read(root.join("project.xgc")).unwrap();
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        for label in [
            "Window",
            "Project Settings",
            "Input",
            "Controller Monitor",
            "Reload Map",
        ] {
            press(w, &mut frame, &mut app, label, None);
        }
        for (name, label) in [("monitor", "Dock Right"), ("side", "Stop Monitor")] {
            press(
                w,
                &mut frame,
                &mut app,
                label,
                Some(&out.join(format!("{name}-{w}.png"))),
            );
        }
        let (screen, _) = frame(&mut app, vec![], None);
        text(&screen, "Controller Monitor");
        assert!(app.windows.pending_change().is_none());
        assert_eq!(fs::read(root.join("project.xgc")).unwrap(), before);
    }
}

#[test]
fn project_options_input_previews_real_bindings_and_rejects_a_broken_replacement() {
    let project = static_project();
    let file = project.0.join("project.xgc");
    let before = fs::read(&file).unwrap();
    let input = project.0.join("controls.ron");
    fs::write(&input,r#"InputMap(actions:{"Leap":[Key(KeyJ)]},axes:{"Lift":(positive:[Key(KeyQ)],negative:[Key(KeyE)])})"#).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    edit(&mut ui);
    click(&mut ui, "Input");
    click(&mut ui, "Input map path");
    enter(&mut ui, "controls.ron");
    click(&mut ui, "Check Bindings");
    let out = ui.frame(vec![]);
    text(&out, "Leap");
    text(&out, "Lift");
    assert_eq!(fs::read(&file).unwrap(), before);
    let good = fs::read(&input).unwrap();
    fs::write(&input, "InputMap(").unwrap();
    click(&mut ui, "Save Project Settings");
    text(
        &ui.frame(vec![]),
        "Invalid input map. Fix the file and try again.",
    );
    assert_eq!(fs::read(&file).unwrap(), before);
    fs::write(&input, &good).unwrap();
    click(&mut ui, "Save Project Settings");
    assert_eq!(
        load_project(&file).unwrap().input.as_deref(),
        Some("controls.ron")
    );
    let mut reopened = EditorState::open(&project.0).unwrap();
    reopened.play(Default::default()).unwrap();
    let map = reopened.input_map().unwrap();
    let mut keys = xgc_sim::InputState::default();
    keys.keys.insert(xgc_sim::KeyCode::KeyJ);
    keys.keys.insert(xgc_sim::KeyCode::KeyE);
    assert!(map.action_down("Leap", &keys));
    assert_eq!(map.axis_value("Lift", &keys), -1.);
    assert_eq!(fs::read(&input).unwrap(), good);
}

#[test]
fn project_options_collision_masks_keep_each_direction_independent_in_play() {
    let project = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    edit(&mut ui);
    click(&mut ui, "Physics");
    click(&mut ui, "Layer name");
    enter(&mut ui, "角色");
    click(&mut ui, "Layer 1");
    text(&ui.frame(vec![]), "Blocked");
    click(&mut ui, "Save Project Settings");
    let manifest = load_project(&project.0.join("project.xgc")).unwrap();
    assert_eq!(manifest.layers.names[&0], "角色");
    assert_eq!(manifest.layers.masks[&0], u32::MAX - 2);
    assert!(!manifest.layers.masks.contains_key(&1));
    let mut reopened = EditorState::open(&project.0).unwrap();
    reopened.play(Default::default()).unwrap();
    let masks = reopened.world().collision_masks();
    let [a, b, c] = [0, 1, 31].map(|i| LayerIndex::new(i).unwrap());
    assert!(!masks.allows_pair(a, b));
    assert!(masks.allows_pair(a, c));
}

#[test]
fn project_options_content_refreshes_index_and_stops_external_roots() {
    let project = static_project();
    let root = &project.0;
    fs::create_dir(root.join("Models")).unwrap();
    fs::write(root.join("Models/New.glb"), b"").unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(root).unwrap(), 1280);
    let before = fs::read(root.join("project.xgc")).unwrap();
    edit(&mut ui);
    click(&mut ui, "Content");
    click(&mut ui, "Add Search Path");
    enter(&mut ui, "../outside");
    click(&mut ui, "Save Project Settings");
    text(
        &ui.frame(vec![]),
        "Use an existing folder inside the project.",
    );
    assert_eq!(fs::read(root.join("project.xgc")).unwrap(), before);
    click(&mut ui, "Cancel");
    click(&mut ui, "Edit Settings");
    assert!(ui.app.state.assets().is_empty());
    click(&mut ui, "Resources");
    let mut all = super::super::super::key(egui::Key::A);
    if let egui::Event::Key { modifiers, .. } = &mut all {
        *modifiers = egui::Modifiers::COMMAND;
    }
    ui.frame(vec![all, egui::Event::Paste("Models".into())]);
    click(&mut ui, "Save Project Settings");
    assert_eq!(
        load_project(&root.join("project.xgc"))
            .unwrap()
            .content
            .models,
        "Models"
    );
    assert!(ui
        .app
        .state
        .assets()
        .iter()
        .any(|a| a.path == "Models/New.glb"));
    assert!(ui
        .app
        .assets
        .as_ref()
        .unwrap()
        .iter()
        .any(|a| a.path == "Models/New.glb"));
    assert!(EditorState::open(root)
        .unwrap()
        .assets()
        .iter()
        .any(|a| a.path == "Models/New.glb"));
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn project_options_three_widths_keep_the_manifest_read_only() {
    use super::super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let before = fs::read(root.join("project.xgc")).unwrap();
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        for (label, stage) in [
            ("Window", None),
            ("Project Settings", None),
            ("Edit Settings", None),
            ("Input", None),
            ("Check Bindings", None),
            ("Content", Some("bindings")),
            ("Physics", Some("folders")),
            ("Layer 1", Some("physics")),
            ("Dock Right", Some("filtered")),
            ("Input", Some("physics-side")),
            ("Content", Some("bindings-side")),
            ("Cancel", Some("folders-side")),
        ] {
            let file = stage.map(|s| out.join(format!("{s}-{width}.png")));
            press(width, &mut frame, &mut app, label, file.as_deref());
        }
        assert!(app.windows.pending_change().is_none());
        assert_eq!(fs::read(root.join("project.xgc")).unwrap(), before);
    }
}

#[test]
#[ignore = "需要与 XGC_PLAYER 同目录的 xgc-cli"]
fn project_options_pack_reloads_input_and_physics_and_search_priority() {
    let project = static_project();
    let tmp = super::super::Scratch::new();
    let root = &project.0;
    // 场景只含内建网格，避免测试夹具里未附带源资产的预制体阻断整包验证。
    xgc_store::save_world(
        &root.join("showcase.json"),
        &EditorState::demo().world().world_data(),
    )
    .unwrap();
    fs::write(
        root.join("keys.ron"),
        r#"InputMap(actions:{"Leap":[Key(KeyK)]})"#,
    )
    .unwrap();
    fs::create_dir(root.join("Library")).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(root).unwrap(), 1440);
    edit(&mut ui);
    click(&mut ui, "Input");
    click(&mut ui, "Input map path");
    enter(&mut ui, "keys.ron");
    click(&mut ui, "Physics");
    click(&mut ui, "Layer 1");
    click(&mut ui, "Content");
    click(&mut ui, "Add Search Path");
    enter(&mut ui, "Library");
    click(&mut ui, "Save Project Settings");
    let cli = std::path::PathBuf::from(std::env::var_os("XGC_PLAYER").unwrap())
        .with_file_name(format!("xgc{}", std::env::consts::EXE_SUFFIX));
    let pack = tmp.0.join("package");
    let output = std::process::Command::new(cli)
        .arg("pack")
        .arg(root)
        .arg(&pack)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (cooked, _) = xgc_host::CookedSession::open(&pack, None, None).unwrap();
    assert_eq!(cooked.runtime().search_paths, ["Library"]);
    assert_eq!(cooked.runtime().layers.masks[&0], u32::MAX - 2);
    let bindings = cooked.input_map().unwrap().unwrap();
    let mut state = xgc_sim::InputState::default();
    state.keys.insert(xgc_sim::KeyCode::KeyK);
    assert!(bindings.action_down("Leap", &state));
}

#[test]
fn project_options_browsing_preserves_explicit_all_mask_and_empty_shader_path() {
    let project = static_project();
    let file = project.0.join("project.xgc");
    let mut p = load_project(&file).unwrap();
    p.layers.masks.insert(0, u32::MAX);
    p.content.shaders = Some(String::new());
    xgc_store::save_project(&file, &p).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    edit(&mut ui);
    for label in ["Physics", "Content", "Input", "Quality"] {
        click(&mut ui, label);
        ui.frame(vec![]);
        assert!(
            ui.app.windows.pending_change().is_none(),
            "{label} caused an edit"
        );
    }
    click(&mut ui, "Graphics");
    click(&mut ui, "ACES");
    click(&mut ui, "Off");
    click(&mut ui, "Save Project Settings");
    p.render.tone_map = xgc_base::render_settings::ToneMapMode::Off;
    assert_eq!(load_project(&file).unwrap(), p);
}

#[test]
fn project_options_search_order_changes_the_resolved_file_only_after_save() {
    let project = static_project();
    let root = &project.0;
    for directory in ["A", "B"] {
        fs::create_dir(root.join(directory)).unwrap();
        fs::write(
            root.join(directory).join("same.lua"),
            format!("-- {directory}"),
        )
        .unwrap();
    }
    let mut ui = HierarchyUi::with_state(EditorState::open(root).unwrap(), 1280);
    edit(&mut ui);
    click(&mut ui, "Content");
    for directory in ["A", "B"] {
        click(&mut ui, "Add Search Path");
        enter(&mut ui, directory);
    }
    click(&mut ui, "Down");
    assert!(ui.app.state.asset_paths().resolve("same.lua").is_err());
    click(&mut ui, "Save Project Settings");
    let resolved = |ui: &HierarchyUi<'_>| {
        fs::read_to_string(ui.app.state.asset_paths().resolve("same.lua").unwrap()).unwrap()
    };
    assert_eq!(resolved(&ui), "-- B");
    click(&mut ui, "Edit Settings");
    click(&mut ui, "Add Search Path");
    enter(&mut ui, "./A");
    click(&mut ui, "Save Project Settings");
    text(&ui.frame(vec![]), "Remove the duplicate search path.");
    assert_eq!(resolved(&ui), "-- B");
    click(&mut ui, "Cancel");
    click(&mut ui, "Edit Settings");
    click(&mut ui, "Remove");
    click(&mut ui, "Save Project Settings");
    assert_eq!(resolved(&ui), "-- A");
}
