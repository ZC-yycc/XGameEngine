//! 从窗口读写临时工程的真实构建配置，覆盖丢草稿、选错启动场景和失败重试。
use super::{click, egui, enter, fs, static_project, text, EditorState, HierarchyUi, Scratch};
use std::path::Path;

const FILE: &str = "export.windows.json";

fn open(root: &Path) -> HierarchyUi<'static> {
    let mut ui = HierarchyUi::with_state(EditorState::open(root).unwrap(), 1280);
    click(&mut ui, "Export Game");
    ui
}

#[test]
fn build_profiles_show_actual_startup_and_save_only_the_profile() {
    let tmp = static_project();
    let root = &tmp.0;
    let before = fs::read(root.join("project.xgc")).unwrap();
    let file = root.join(FILE);
    let data = r#"{"scene":"empty.json","quality":"Low","name":"星港","version":"1.2.3","output":"体验版","platform":"windows-x86_64"}"#;
    fs::write(&file, data).unwrap();
    let mut ui = open(root);
    let out = ui.frame(vec![]);
    for label in ["empty.json", "星港.exe", "1.2.3", "Low", "Check Project"] {
        text(&out, label);
    }
    click(&mut ui, "Edit Profile");
    click(&mut ui, "Diagnostics");
    assert_eq!(fs::read_to_string(&file).unwrap(), data);
    click(&mut ui, "Save Profile");
    let mut expected: serde_json::Value = serde_json::from_str(data).unwrap();
    expected["diagnostics"] = true.into();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap(),
        expected
    );
    assert_eq!(fs::read(root.join("project.xgc")).unwrap(), before);
    let mut reopened = open(root);
    text(&reopened.frame(vec![]), "Diagnostics on");
}

#[test]
fn build_profiles_protect_hidden_changes_reject_a_race_and_allow_reload() {
    let tmp = static_project();
    let file = tmp.0.join(FILE);
    let mut ui = open(&tmp.0);
    click(&mut ui, "Edit Profile");
    click(&mut ui, "Application name");
    enter(&mut ui, "玩家样例");
    click(&mut ui, "Hide");
    click(&mut ui, "Build draft");
    assert!(ui.app.windows.pending_change().is_some());
    let close = super::super::unsaved::request_close(&mut ui);
    assert!(close.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::CancelClose));
    click(&mut ui, "Project");
    assert!(ui.app.prompt.is_none());
    assert!(!file.exists());
    let other = r#"{"name":"Other"}"#;
    fs::write(&file, other).unwrap();
    click(&mut ui, "Save Profile");
    let out = ui.frame(vec![]);
    text(&out, "Profile changed on disk. Cancel and reload.");
    text(&out, "玩家样例");
    assert_eq!(fs::read_to_string(&file).unwrap(), other);
    click(&mut ui, "Cancel");
    click(&mut ui, "Reload");
    text(&ui.frame(vec![]), "Other.exe");
    assert!(ui.app.windows.pending_change().is_none());
}

#[test]
fn build_profiles_reject_bad_inputs_without_replacing_the_previous_file() {
    let tmp = static_project();
    let file = tmp.0.join(FILE);
    for (label, value) in [
        ("Application name", "../other"),
        ("1.0.0", "1.2.80000"),
        ("Folder name", "../build"),
        ("Optional PNG", "missing.png"),
    ] {
        let mut ui = open(&tmp.0);
        click(&mut ui, "Edit Profile");
        click(&mut ui, label);
        enter(&mut ui, value);
        click(&mut ui, "Save Profile");
        assert!(!file.exists(), "{label}");
        assert!(ui.app.windows.pending_change().is_some());
        text(&ui.frame(vec![]), "Save Profile");
    }
    let bad = r#"{"publisher_key":"bad"}"#;
    fs::write(&file, bad).unwrap();
    let mut ui = open(&tmp.0);
    text(
        &ui.frame(vec![]),
        "Cannot read export.windows.json. Fix it and reload.",
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), bad);
    fs::write(&file, "{}").unwrap();
    click(&mut ui, "Reload");
    click(&mut ui, "Edit Profile");
    click(&mut ui, "Application name");
    enter(&mut ui, "Retry");
    click(&mut ui, "Save Profile");
    assert!(fs::read_to_string(file).unwrap().contains("Retry"));
}

#[test]
fn build_profiles_do_not_export_changed_settings_or_reuse_a_stale_scene() {
    let tmp = static_project();
    let file = tmp.0.join(FILE);
    fs::write(&file, r#"{"scene":"empty.json"}"#).unwrap();
    let mut ui = open(&tmp.0);
    fs::write(&file, r#"{"scene":"showcase.json"}"#).unwrap();
    click(&mut ui, "Export");
    assert!(!ui.app.windows.exporting());
    text(
        &ui.frame(vec![]),
        "Profile changed on disk. Reload before exporting.",
    );
    click(&mut ui, "Reload");
    click(&mut ui, "Edit Profile");
    click(&mut ui, "Diagnostics");
    let path = tmp.0.join("project.xgc");
    let mut changed = super::load_project(&path).unwrap();
    changed.name = "New Title".into();
    xgc_store::save_project(&path, &changed).unwrap();
    click(&mut ui, "Save Profile");
    text(
        &ui.frame(vec![]),
        "Project changed on disk. Reopen it before saving.",
    );
    assert!(ui.app.windows.pending_change().is_some());
    assert_eq!(
        fs::read_to_string(file).unwrap(),
        r#"{"scene":"showcase.json"}"#
    );
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn build_profiles_at_three_widths() {
    use super::super::gpu::{frames_at, press};
    use crate::app::EditorApp;
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let before = fs::read(root.join(FILE)).unwrap();
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        for (label, stage) in [
            ("Export Game", None),
            ("Edit Profile", Some("overview")),
            ("Diagnostics", Some("profile")),
            ("Hide", Some("edited")),
            ("Build draft", Some("hidden")),
            ("Dock Right", None),
            ("Cancel", Some("profile-side")),
            ("Open Scene List", Some("overview-side")),
            ("Build Profiles", Some("order-side")),
        ] {
            let file = stage.map(|s| out.join(format!("{s}-{width}.png")));
            press(width, &mut frame, &mut app, label, file.as_deref());
        }
        assert!(app.windows.pending_change().is_none());
        let plugins = &app
            .state
            .project
            .as_ref()
            .unwrap()
            .manifest()
            .native_plugins;
        assert!(!plugins.is_empty() && app.play_trust.check(plugins).is_err());
        press(width, &mut frame, &mut app, "Export", None);
        assert!(!app.windows.exporting());
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("denied-{width}.png"))),
        );
        text(
            &screen,
            "Native plugin permission required. Reopen with verified grants.",
        );
        assert_eq!(fs::read(root.join(FILE)).unwrap(), before);
    }
}

#[test]
#[ignore = "需要本次构建的 xgc.exe 和 xgc-game.exe"]
fn build_profiles_real_check_launch_failure_and_rebuild() {
    use std::time::{Duration, Instant};
    let tmp = Scratch::new();
    let root = tmp.0.join("Source");
    xgc_store::ProjectSession::create(&root, "main", EditorState::demo().world(), &[]).unwrap();
    let mut ui = open(&root);
    for (label, value) in [("Application name", "Orbit"), ("Folder name", "Build")] {
        if label == "Application name" {
            click(&mut ui, "Edit Profile");
        }
        click(&mut ui, label);
        enter(&mut ui, value);
    }
    click(&mut ui, "Save Profile");
    let mut ui = open(&root);
    let run = |ui: &mut HierarchyUi<'_>, action: &str, result: &str| {
        click(ui, action);
        let start = Instant::now();
        while ui.app.windows.exporting() {
            assert!(start.elapsed() < Duration::from_secs(90));
            std::thread::sleep(Duration::from_millis(60));
            ui.frame(vec![]);
        }
        let screen = ui.frame(vec![]);
        text(&screen, result);
        text(&screen, "Copy Log");
        if result == "Launch verified" {
            for step in ["Check", "Package", "Test launch", "Publish"] {
                text(&screen, step);
            }
        } else if result == "Export failed" {
            text(&screen, "Failed at Check");
            text(&screen, "[input.parse]  input.ron");
        }
    };
    let dir = tmp.0.join("Build");
    run(&mut ui, "Check Project", "Project check passed");
    assert!(!dir.exists());
    click(&mut ui, "Profile");
    let one_off = tmp.0.join("Once");
    let hint = "Override for this export only (absolute folder)";
    click(&mut ui, hint);
    enter(&mut ui, one_off.to_str().unwrap());
    run(&mut ui, "Export", "Launch verified");
    assert!(one_off.join("Orbit.exe").is_file() && !dir.exists());
    click(&mut ui, "Profile");
    text(&ui.frame(vec![]), hint);
    run(&mut ui, "Export", "Launch verified");
    let exe = dir.join("Orbit.exe");
    let pak = dir.join("Orbit.xgpak");
    let snapshot = || {
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        let archive = xgc_asset::game::Archive::open(&pak, None).unwrap();
        (
            fs::read(&pak).unwrap(),
            fs::read(&exe).unwrap(),
            archive.verify(None, |_| None).unwrap().manifest.signature,
        )
    };
    let good = snapshot();
    let input = root.join("input.ron");
    let bytes = fs::read(&input).unwrap();
    fs::write(&input, "InputMap(").unwrap();
    run(&mut ui, "Export", "Export failed");
    assert!(snapshot() == good);
    fs::write(input, bytes).unwrap();
    click(&mut ui, "Edit Profile");
    click(&mut ui, "1.0.0");
    enter(&mut ui, "2.1.0");
    click(&mut ui, "Save Profile");
    run(&mut ui, "Export", "Launch verified");
    click(&mut ui, "Changes only");
    text(&ui.frame(vec![]), "Changed");
    let rebuilt = snapshot();
    assert!(good.1 != rebuilt.1);
    assert_eq!(good.2, rebuilt.2);
    assert_eq!(
        xgc_asset::game::Archive::open(&pak, None)
            .unwrap()
            .version(),
        "2.1.0"
    );
    if let Some(out) = std::env::var_os("XGC_WINDOWS_OUTPUT") {
        let out = std::path::PathBuf::from(out);
        for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
            let mut frame = super::super::gpu::frames_at(width, height, Instant::now);
            // 每个尺寸创建独立 GPU。只传递真实导出结果，不能跨设备复用视口纹理。
            let mut viewer = open(&root);
            viewer.app.windows.export = ui.app.windows.export.take();
            for _ in 0..3 {
                frame(&mut viewer.app, vec![], None);
            }
            let file = out.join(format!("report-{width}.png"));
            let (screen, _) = frame(&mut viewer.app, vec![], Some(&file));
            text(&screen, "Launch verified");
            text(&screen, "Changes only");
            text(&screen, "Orbit.exe");
            ui.app.windows.export = viewer.app.windows.export.take();
        }
    }
}

#[test]
fn build_profiles_select_registered_scene_and_quality_without_changing_project_startup() {
    let tmp = static_project();
    let mut ui = open(&tmp.0);
    for label in [
        "Edit Profile",
        "Project startup",
        "empty.json",
        "Project quality",
        "High",
        "Save Profile",
    ] {
        click(&mut ui, label);
    }
    let doc: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.0.join(FILE)).unwrap()).unwrap();
    assert_eq!(doc["scene"], "empty.json");
    assert_eq!(doc["quality"], "High");
    let m = super::load_project(&tmp.0.join("project.xgc")).unwrap();
    assert_eq!(m.scene_catalog.entry_scene, "showcase.json");
}

#[test]
fn build_profiles_show_icon_and_unindexed_dependencies() {
    let tmp = static_project();
    let path = tmp.0.join("project.xgc");
    let mut m = super::load_project(&path).unwrap();
    m.scene_catalog.build_order = vec!["showcase.json".into()];
    xgc_store::save_project(&path, &m).unwrap();
    let mut ui = open(&tmp.0);
    let screen = ui.frame(vec![]);
    text(&screen, "Template icon");
    text(&screen, "Build order  1");
    click(&mut ui, "Dependencies");
    let screen = ui.frame(vec![]);
    text(&screen, "Registered scenes  2");
    text(&screen, "empty.json");
    click(&mut ui, "Back to profile");
    click(&mut ui, "Build order  1");
    let screen = ui.frame(vec![]);
    text(&screen, "0    showcase.json");
    text(&screen, "Back to profile");
    assert!(super::visible_text(&screen, "empty.json").is_none());
}

#[test]
#[ignore = "实际调用同目录 CLI 验证缺失资源的定位与导出阶段"]
fn build_profiles_show_failed_stage_and_model_reference() {
    let tmp = Scratch::new();
    let root = tmp.0.join("Source");
    xgc_store::ProjectSession::create(&root, "board", EditorState::demo().world(), &[]).unwrap();
    let mut ui = open(&root);
    let scene = root.join("scenes/board.json");
    let original = fs::read_to_string(&scene).unwrap();
    assert!(original.contains("builtin://"));
    let broken = original.replacen("builtin://", "Models/缺失/", 1);
    fs::write(&scene, &broken).unwrap();
    click(&mut ui, "Export");
    assert!(ui.app.windows.exporting());
    let start = std::time::Instant::now();
    while ui.app.windows.exporting() {
        assert!(start.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(20));
        ui.frame(vec![]);
    }
    let screen = ui.frame(vec![]);
    text(&screen, "Export failed");
    text(&screen, "Failed at Check");
    text(&screen, "Missing model");
    text(&screen, "scenes/board.json   #1   model");
    text(&screen, "Models/缺失/quad");
    text(&screen, "Copy reference");
    assert!(super::visible_text(&screen, "Publish").is_none());
    let before = ui.app.state.selected();
    click(&mut ui, "Locate Field");
    assert_eq!(ui.app.state.selected(), before);
    assert!(ui
        .app
        .status
        .as_deref()
        .is_some_and(|s| s.contains("changed")));
    assert_eq!(fs::read_to_string(scene).unwrap(), broken);
}

#[test]
#[ignore = "同目录 CLI、GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只读核对实际引用"]
fn build_profiles_audit_dependencies_at_three_widths() {
    use super::super::gpu::{frames_at, press};
    use crate::app::EditorApp;
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        for label in ["Export Game", "Dock Right", "Dependencies"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("dependencies-{width}.png"))),
        );
        for label in ["Registered scenes  4", "input.ron", "Native plugins  1"] {
            text(&screen, label);
        }
        press(width, &mut frame, &mut app, "Back to profile", None);
        press(width, &mut frame, &mut app, "Check Project", None);
        press(width, &mut frame, &mut app, "Show Inspector", None);
        let start = Instant::now();
        while app.windows.exporting() {
            assert!(start.elapsed().as_secs() < 60);
            frame(&mut app, vec![], None);
        }
        press(width, &mut frame, &mut app, "Export Game", None);
        press(width, &mut frame, &mut app, "Resolved references  26", None);
        press(width, &mut frame, &mut app, "Concrete.mat", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("references-{width}.png"))),
        );
        text(&screen, "Project check passed");
        text(&screen, "Copy path");
        text(&screen, "Resources/Materials/Concrete.mat");
        text(&screen, "guid://235b50780baf2866df65bddf31c31470");
        text(&screen, "scenes/showcase.json   #12   asset");
        press(width, &mut frame, &mut app, "Locate Field", None);
        frame(&mut app, vec![], None);
        let (view, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("field-{width}.png"))),
        );
        assert_eq!(app.state.selected().map(|id| id.raw()), Some(12));
        text(&view, "Concrete.mat");
        assert!(!app.state.is_dirty());
    }
}

#[test]
#[ignore = "实际调用 CLI 体检缺失字段，使用临时工程"]
fn build_profile_jump_from_missing_asset() {
    let tmp = Scratch::new();
    let root = tmp.0.join("Source");
    xgc_store::ProjectSession::create(&root, "board", EditorState::demo().world(), &[]).unwrap();
    let scene = root.join("scenes/board.json");
    let broken =
        fs::read_to_string(&scene)
            .unwrap()
            .replacen("builtin://quad", "Models/Absent.glb", 1);
    assert!(broken.contains("Models/Absent.glb"));
    fs::write(&scene, &broken).unwrap();
    let mut ui = open(&root);
    check_missing(&mut ui);
    let pin = ui
        .app
        .state
        .world()
        .entity_keys()
        .map(|(id, _)| id)
        .find(|id| id.raw() != 1)
        .unwrap();
    ui.app.state.select(Some(pin));
    ui.app.state.toggle_inspector_pin();
    click(&mut ui, "Locate Field");
    assert_eq!(ui.app.state.selected(), Some(pin));
    assert_eq!(ui.app.state.inspector_pin(), Some(pin));
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap()
        .contains("Unlock Inspector"));
    ui.app.state.toggle_inspector_pin();
    click(&mut ui, "Locate Field");
    let screen = ui.frame(vec![]);
    assert_eq!(ui.app.state.selected().map(|id| id.raw()), Some(1));
    text(&screen, "Broken reference");
    assert_eq!(fs::read_to_string(scene).unwrap(), broken);
    assert!(!ui.app.state.is_dirty());
}

fn check_missing(ui: &mut HierarchyUi<'_>) {
    click(ui, "Check Project");
    let start = std::time::Instant::now();
    while ui.app.windows.exporting() {
        assert!(start.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(20));
        ui.frame(vec![]);
    }
    text(&ui.frame(vec![]), "Missing model");
}

#[test]
#[ignore = "实际调用 CLI 检查另一个场景，使用临时工程"]
fn build_profile_jump_other_scene_preserves_draft_and_rechecks_repaired_asset() {
    use xgc_base::{scene_catalog::SceneCatalog, EntityId};
    let tmp = Scratch::new();
    let root = tmp.0.join("Source");
    xgc_store::ProjectSession::create(&root, "board", EditorState::demo().world(), &[]).unwrap();
    let source = "scenes/board.json";
    let target = "scenes/other.json";
    let original = fs::read_to_string(root.join(source)).unwrap();
    let broken = original.replacen("builtin://quad", "Resources/Absent.glb", 1);
    fs::write(root.join(target), &broken).unwrap();
    let file = root.join("project.xgc");
    let mut manifest = super::load_project(&file).unwrap();
    manifest.scene_catalog = SceneCatalog::from_world_paths(source, [source, target]);
    manifest.scene_catalog.build_order.push(source.into());
    xgc_store::save_project(&file, &manifest).unwrap();
    let mut ui = open(&root);
    check_missing(&mut ui);
    let first = EntityId::from_raw(1);
    ui.app
        .state
        .set_entity_position(first, [3., 7., 11.])
        .unwrap();
    let draft = ui.app.state.world().world_data();
    click(&mut ui, "Locate Field");
    assert!(ui.app.prompt.is_some());
    click(&mut ui, "Cancel");
    assert_eq!(ui.app.state.current_scene(), Some(source));
    assert_eq!(ui.app.state.world().world_data(), draft);
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(fs::read_to_string(root.join(source)).unwrap(), original);
    let assets = root.join("Resources");
    fs::create_dir_all(&assets).unwrap();
    let model = assets.join("Absent.glb");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame/Resources/Box.glb"),
        &model,
    )
    .unwrap();
    click(&mut ui, "Locate Field");
    assert!(ui.app.prompt.is_none());
    assert!(ui.app.status.as_deref().unwrap().contains("changed"));
    assert_eq!(ui.app.state.world().world_data(), draft);
    fs::remove_file(model).unwrap();
    click(&mut ui, "Locate Field");
    click(&mut ui, "Save and Open");
    assert_eq!(ui.app.state.current_scene(), Some(target));
    assert_eq!(ui.app.state.selected(), Some(first));
    assert_eq!(ui.app.field_query, "render.mesh");
    assert_eq!(fs::read_to_string(root.join(target)).unwrap(), broken);
    assert_ne!(fs::read_to_string(root.join(source)).unwrap(), original);
}

#[test]
fn settings_guard_delayed_profile_must_not_cross_projects_with_identical_files() {
    let original = static_project();
    let other = static_project();
    let mut ui = open(&original.0);
    click(&mut ui, "Edit Profile");
    click(&mut ui, "Diagnostics");
    assert!(ui.app.windows.pending_build());
    ui.app.state = EditorState::open(&other.0).unwrap();
    click(&mut ui, "Save Profile");
    assert!(!other.0.join(FILE).exists(), "旧构建配置写入了另一工程");
    assert!(ui.app.windows.pending_build());
}
