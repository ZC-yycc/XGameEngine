//! 从真实项目栏进入，证明同名工程可区分、另存后写入的根与历史同时切换。
use super::{egui, key, text, unsaved::click, visible_text, EditorState, HierarchyUi};
use crate::{app::first_frame_tests::static_project, scratch::Scratch};
use std::{fs, path::Path};

fn workspace(root: &Path) -> HierarchyUi<'static> {
    HierarchyUi::with_state(EditorState::open(root).unwrap(), 1280)
}

// galley.text() 是排版前的全文。只能用实际绘制的字形判断省略号后面还能看到什么。
fn drawn_paths(output: &egui::FullOutput, in_bar: bool) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|item| {
            let egui::epaint::Shape::Text(shape) = &item.shape else {
                return None;
            };
            let rect = shape.galley.rect.translate(shape.pos.to_vec2());
            if (shape.pos.y < 36.) != in_bar || !item.clip_rect.contains(rect.center()) {
                return None;
            }
            let shown: String = shape.galley.rows.iter().map(|row| row.text()).collect();
            shown.contains(['/', '\\']).then_some(shown)
        })
        .collect()
}

fn long_root(tmp: &Scratch, branch: &str) -> std::path::PathBuf {
    let parent = tmp.0.join("共同的制作目录".repeat(7)).join(branch);
    fs::create_dir_all(&parent).unwrap();
    let root = parent.join("跳台 试作 1440");
    xgc_store::ProjectSession::create(&root, "Main", &xgc_world::World::new(), &[]).unwrap();
    root
}

#[test]
fn long_project_bar_keeps_the_actual_folder_visible() {
    let tmp = Scratch::new();
    let root = long_root(&tmp, "作品甲");
    let suffix = Path::new("作品甲").join("跳台 试作 1440");
    for width in [1280, 1440, 1920] {
        let mut ui = HierarchyUi::with_state(EditorState::open(&root).unwrap(), width);
        ui.frame(vec![]);
        let frame = ui.frame(vec![]);
        let shown = drawn_paths(&frame, true);
        assert!(
            shown.iter().any(|s| s.ends_with(suffix.to_str().unwrap())),
            "{width} 工程栏实际显示 {shown:?}"
        );
        assert_eq!(
            shown.join("").matches("跳台 试作 1440").count(),
            1,
            "工程名与目录相同时只显示一次，给父目录留位置"
        );
        assert!(ui
            .app
            .window_title()
            .ends_with(super::expected_project_path(&root).to_str().unwrap()));
    }
}

#[test]
fn long_project_recent_paths_distinguish_same_named_folders() {
    let tmp = Scratch::new();
    let roots = ["作品甲", "作品乙"].map(|branch| {
        let nested = Path::new(branch).join("共用的关卡制作子目录".repeat(3));
        long_root(&tmp, nested.to_str().unwrap())
    });
    let mut ui = workspace(&roots[0]);
    ui.app.recent = Default::default();
    for root in &roots {
        ui.app.recent.remember(root, None).unwrap();
    }
    click(&mut ui, "Project");
    let shown = drawn_paths(&ui.frame(vec![]), false);
    for branch in ["作品甲", "作品乙"] {
        assert!(
            shown.iter().any(|s| s.contains(branch)),
            "最近工程实际显示 {shown:?}"
        );
    }
    click(&mut ui, "Open Recent");
    assert_eq!(
        ui.app.state.project_root().unwrap().canonicalize().unwrap(),
        roots[1].canonicalize().unwrap()
    );
    let frame = ui.frame(vec![]);
    let current = drawn_paths(&frame, true);
    assert!(
        current.iter().any(|s| s.contains("作品乙")),
        "切换后仍需看清副本位置 {current:?}"
    );
    #[cfg(windows)]
    {
        click(&mut ui, "Export Game");
        let paths = drawn_paths(&ui.frame(vec![]), false);
        assert!(
            paths.iter().any(|s| s.contains("作品乙")),
            "导出前仍可识别来源 {paths:?}"
        );
        click(&mut ui, "Cancel");
    }
    let before = fs::read(roots[0].join("scenes/Main.json")).unwrap();
    click(&mut ui, "Entity");
    click(&mut ui, "Save");
    assert_eq!(fs::read(roots[0].join("scenes/Main.json")).unwrap(), before);
    assert_eq!(EditorState::open(&roots[1]).unwrap().entities().len(), 1);
}

#[test]
fn opening_a_recent_alias_replaces_only_the_clicked_row_on_disk() {
    let tmp = Scratch::new();
    let first = long_root(&tmp, "作品甲");
    let second = long_root(&tmp, "作品乙");
    // 用等价的绝对路径模拟 Windows 短目录名，确保未启用 8.3 的机器也会验证。
    let alias = second.join("..").join(second.file_name().unwrap());
    let list = tmp.0.join("recent.txt");
    let mut ui = workspace(&first);
    ui.app.recent = xgc_store::project::RecentProjects::at(list.clone());
    ui.app.recent.remember(&first, None).unwrap();
    ui.app.recent.remember(&alias, None).unwrap();
    click(&mut ui, "Project");
    click(&mut ui, "Open Recent");
    let expected = [super::expected_project_path(&second), first];
    assert_eq!(ui.app.recent.roots(), expected);
    assert_eq!(
        xgc_store::project::RecentProjects::at(list).roots(),
        expected
    );
}

#[test]
fn long_project_name_keeps_its_version_when_the_name_itself_is_too_wide() {
    let tmp = Scratch::new();
    let name = format!("{}-B2026", "跳台完整版".repeat(12));
    let root = tmp.0.join(&name);
    xgc_store::ProjectSession::create(&root, "Main", &xgc_world::World::new(), &[]).unwrap();
    let mut ui = workspace(&root);
    let frame = ui.frame(vec![]);
    let label = frame
        .shapes
        .iter()
        .find_map(|item| match &item.shape {
            egui::epaint::Shape::Text(shape)
                if shape.pos.y < 36. && shape.galley.text().contains("跳台") =>
            {
                Some(shape)
            }
            _ => None,
        })
        .unwrap();
    assert!(label.galley.rows[0].text().ends_with("-B2026"));
    assert!(!label.galley.elided);
    assert!(ui.app.window_title().contains(&name));
}

#[cfg(windows)]
#[test]
fn long_project_export_shows_the_source_folder() {
    let tmp = Scratch::new();
    let root = long_root(&tmp, "作品乙");
    let mut ui = workspace(&root);
    click(&mut ui, "Export Game");
    let shown = drawn_paths(&ui.frame(vec![]), false);
    assert!(
        shown.iter().any(|s| s.ends_with(r"作品乙\跳台 试作 1440")),
        "导出窗口实际显示 {shown:?}"
    );
}

#[cfg(windows)]
#[test]
fn game_export_opens_from_the_project_bar_and_protects_drafts() {
    let source = static_project();
    let mut ui = workspace(&source.0);
    click(&mut ui, "Export Game");
    let out = ui.frame(vec![]);
    assert!(ui.app.prompt.is_none());
    text(&out, "Build Profiles");
    text(&out, "Export Windows Game");
    text(&out, "Export");
    click(&mut ui, "Cancel");
    assert!(ui.app.prompt.is_none());
    click(&mut ui, "Entity");
    assert!(ui.app.state.is_dirty());
    click(&mut ui, "Export Game");
    text(&ui.frame(vec![]), "Save the current scene first");
    assert!(ui.app.state.is_dirty());
}

fn specify(ui: &mut HierarchyUi<'_>, path: &Path) {
    click(ui, "Save As");
    text(&ui.frame(vec![]), "Save Project As");
    ui.frame(vec![egui::Event::Text(path.display().to_string())]);
    click(ui, "Review Copy");
}

#[test]
fn distinguish_same_name_before_editing() {
    let source = static_project();
    let release = Scratch::new();
    fs::write(source.0.join("project.xgc.in"), "").unwrap();
    fs::write(source.0.join("files.txt"), "").unwrap();
    let copy = release.0.join("projects").join("XGame");
    fs::create_dir_all(&copy).unwrap();
    fs::write(release.0.join("release.json"), "{}").unwrap();
    fs::write(release.0.join("Open-Editor.cmd"), "").unwrap();
    for file in ["project.xgc", "showcase.json", "empty.json"] {
        fs::copy(source.0.join(file), copy.join(file)).unwrap();
    }
    for (path, label) in [(&source.0, "Source project"), (&copy, "Build copy")] {
        let mut ui = workspace(path);
        let out = ui.frame(vec![]);
        let title = ui.app.window_title();
        let expected = super::expected_project_path(path);
        assert_eq!(
            title,
            format!("XGC Editor  |  {label}   首帧  |  {}", expected.display())
        );
        text(&out, label);
        text(&out, "Open Folder");
        text(&out, "Save As");
        assert_eq!(ui.app.state.project_name(), Some("首帧"));
        assert!(!ui.app.state.is_dirty());
        assert!(ui.app.state.save_project_as(release.0.join("new")).is_err());
        assert!(!release.0.join("new").exists());
    }
}

#[cfg(any(unix, windows))]
#[test]
fn linked_content_is_not_followed() {
    let source = static_project();
    let other = Scratch::new();
    let link = source.0.join("Resources");
    let target = other.0.join("copy");
    fs::write(other.0.join("file.meta"), "outside").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other.0, &link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(&link)
        .arg(&other.0)
        .output()
        .unwrap()
        .status
        .success());
    let mut state = EditorState::open(&source.0).unwrap();
    assert!(state.save_project_as(&target).unwrap_err().contains("链接"));
    assert!(!target.exists());
    assert_eq!(fs::read(other.0.join("file.meta")).unwrap(), b"outside");
}

#[test]
fn game_export_copy_keeps_settings_and_notices_without_extra_root_files() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("副本");
    for name in ["export.windows.json", "PROJECT-LICENSES.txt", "notes.txt"] {
        fs::write(source.0.join(name), name).unwrap();
    }
    let mut state = EditorState::open(&source.0).unwrap();
    state.save_project_as(&target).unwrap();
    for name in ["export.windows.json", "PROJECT-LICENSES.txt"] {
        assert_eq!(fs::read_to_string(target.join(name)).unwrap(), name);
    }
    assert!(!target.join("notes.txt").exists());
}

#[test]
fn copy_includes_current_draft_and_reopens_with_its_own_history_and_ids() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("另一份 首帧");
    let mut ui = workspace(&source.0);
    ui.app.state.open_scene("empty.json").unwrap();
    let id = ui.app.state.spawn_entity("草稿").unwrap();
    let original = fs::read(source.0.join("empty.json")).unwrap();
    let manifest = fs::read(source.0.join("project.xgc")).unwrap();
    ui.app.assets = Some(vec![]);
    ui.app.precise.path = "old".into();
    ui.app.asset_query = "old".into();
    specify(&mut ui, &target);
    let out = click(&mut ui, "Save and Switch");
    let commands = &out.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, egui::ViewportCommand::Title(t)
        if t.contains("Standalone") && t.contains("另一份 首帧"))),
        "{commands:?}"
    );
    text(&ui.frame(vec![]), "Standalone");
    assert!(
        ui.app.assets.is_none() && ui.app.precise.path.is_empty() && ui.app.asset_query.is_empty()
    );
    let state = &mut ui.app.state;
    assert_eq!(state.current_scene(), Some("empty.json"));
    assert_eq!(
        state.path().unwrap(),
        target.join("empty.json").canonicalize().unwrap()
    );
    assert!(!state.can_undo() && !state.can_redo() && !state.is_dirty());
    assert!(state.world().key(id).is_some());
    let new = state.spawn_entity("仅副本").unwrap();
    assert_ne!(id, new);
    state.save().unwrap();
    let mut reopened = EditorState::open(&target).unwrap();
    assert_eq!(reopened.current_scene(), Some("showcase.json"));
    reopened.open_scene("empty.json").unwrap();
    assert_eq!(reopened.world().world_data(), state.world().world_data());
    assert_eq!(fs::read(source.0.join("empty.json")).unwrap(), original);
    assert_eq!(fs::read(source.0.join("project.xgc")).unwrap(), manifest);
}

#[test]
fn cancel_or_conflict_keeps_original_draft() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("copy");
    let mut ui = workspace(&source.0);
    let id = ui.app.state.spawn_entity("草稿").unwrap();
    specify(&mut ui, &target);
    ui.frame(vec![key(egui::Key::Escape)]);
    assert!(visible_text(&ui.frame(vec![]), "Save Project As").is_none());
    assert!(!target.exists());
    specify(&mut ui, &target);
    let file = source.0.join("showcase.json");
    let mut external = fs::read(&file).unwrap();
    external.push(b' ');
    fs::write(&file, &external).unwrap();
    click(&mut ui, "Save and Switch");
    text(&ui.frame(vec![]), "Save Project As");
    text(
        &ui.frame(vec![]),
        "Copy failed. Check the source, destination and disk space, then review again.",
    );
    click(&mut ui, "Cancel");
    assert!(!target.exists());
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert!(ui.app.state.world().key(id).is_some());
    assert_eq!(fs::read(file).unwrap(), external);
}

#[test]
fn nested_declarations_and_direct_assets_are_independent_and_clean_files_are_exact() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("new");
    let root = &source.0;
    let manifest = root.join("project.xgc");
    let mut data = xgc_store::load_project(&manifest).unwrap();
    data.search_paths.push("Custom/Lookup".into());
    data.input = Some("Config/keyboard.map".into());
    data.scene_catalog = xgc_store::SceneCatalog::from_world_paths(
        "Levels/showcase.json",
        ["Levels/showcase.json", "empty.json"],
    );
    xgc_store::save_project(&manifest, &data).unwrap();
    fs::create_dir(root.join("Levels")).unwrap();
    fs::rename(
        root.join("showcase.json"),
        root.join("Levels/showcase.json"),
    )
    .unwrap();
    let keep = [
        "Config/keyboard.map",
        "Custom/Lookup/table.dat",
        "Resources/ship.fbx",
        "Resources/ship.fbx.meta",
        "Sprites/test.png",
        "Scripts/ai.lua",
    ];
    let skip = [
        "Saves/slot.ron",
        "target/test.png",
        ".git/stale.meta",
        "dist/test.png",
        "project.xgc.in",
        "files.txt",
        "Plugins/trust.txt",
    ];
    for file in keep.into_iter().chain(skip) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file).unwrap();
    }
    let mut editor = EditorState::open(&manifest).unwrap();
    editor.save_project_as(&target).unwrap();
    let mut copy = xgc_store::load_project(&target.join("project.xgc")).unwrap();
    let original = xgc_store::load_project(&manifest).unwrap();
    assert_ne!(copy.game_id, original.game_id);
    copy.game_id = original.game_id.clone();
    assert_eq!(copy, original);
    for file in keep
        .into_iter()
        .chain(["Levels/showcase.json", "empty.json"])
    {
        assert_eq!(
            fs::read(root.join(file)).unwrap(),
            fs::read(target.join(file)).unwrap(),
            "{file}"
        );
    }
    for file in skip {
        assert!(!target.join(file).exists(), "{file}");
    }
    fs::write(target.join("Scripts/ai.lua"), "changed").unwrap();
    assert_eq!(
        fs::read(root.join("Scripts/ai.lua")).unwrap(),
        b"Scripts/ai.lua"
    );
    let paths = editor.asset_paths();
    assert_eq!(
        paths.resolve("table.dat").unwrap().canonicalize().unwrap(),
        target
            .join("Custom/Lookup/table.dat")
            .canonicalize()
            .unwrap()
    );
}

#[test]
fn invalid_destinations_and_a_broken_second_scene_leave_no_partial_copy() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("new");
    let owned = other.0.join("mine");
    fs::write(&owned, "keep").unwrap();
    let mut editor = EditorState::open(&source.0).unwrap();
    let id = editor.spawn_entity("草稿").unwrap();
    for path in [
        &source.0,
        &source.0.join("nested"),
        &other.0,
        &other.0.join("no/parent"),
        &owned,
        Path::new("relative"),
    ] {
        assert!(editor.save_project_as(path).is_err(), "{path:?}");
    }
    assert_eq!(fs::read(&owned).unwrap(), b"keep");
    fs::write(source.0.join("empty.json"), "bad").unwrap();
    assert!(editor
        .save_project_as(&target)
        .unwrap_err()
        .contains("empty.json"));
    assert!(!target.exists());
    assert!(editor.can_undo() && editor.world().key(id).is_some());
    assert!(!source.0.join("nested").exists());
}

#[test]
fn copy_refuses_stale_manifest_play_and_detached_scene() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("copy");
    let mut editor = EditorState::open(&source.0).unwrap();
    editor.play(Default::default()).unwrap();
    assert!(editor.save_project_as(&target).is_err());
    editor.stop();
    let file = source.0.join("project.xgc");
    let mut data = xgc_store::load_project(&file).unwrap();
    data.name = "修改".into();
    xgc_store::save_project(&file, &data).unwrap();
    assert!(editor
        .save_project_as(&target)
        .unwrap_err()
        .contains("项目清单"));
    editor.save_as(other.0.join("standalone.json")).unwrap();
    assert!(editor.save_project_as(&target).is_err());
    assert!(!target.exists());
}

#[test]
#[ignore = "用 XGC_SAVE_PROJECT 的已准备 XGame 验证实际插件、三档项目另存窗口和切换后的 GPU 视口"]
fn copy_xgame_at_three_widths() {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let dest = Scratch::new();
        let target = std::env::var_os("XGC_COPY_OUTPUT")
            .map(|dir| std::path::PathBuf::from(dir).join(format!("独立工程-{width}")))
            .unwrap_or_else(|| dest.0.join("新工程"));
        let state = EditorState::load(&root, false).unwrap();
        let mut app = super::EditorApp::new(state, Default::default());
        app.state
            .set_entity_position(super::EntityId::from_raw(25), [0., 0., 1.5])
            .unwrap();
        use super::gpu::{frames_at, press};
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let shot = |name: &str| out.join(format!("copy-{name}-{width}.png"));
        press(width, &mut frame, &mut app, "Save As", None);
        frame(&mut app, vec![], None);
        let (empty, _) = frame(&mut app, vec![], None);
        frame(
            &mut app,
            vec![egui::Event::Text(target.display().to_string())],
            None,
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Review Copy",
            Some(&shot("form")),
        );
        let screen = frame(&mut app, vec![], None).0;
        for label in [
            "Save Project As",
            "Current project",
            "Destination",
            "New game ID",
            "Copy size",
            "Free space",
            "Save and Switch",
            "Cancel",
        ] {
            text(&screen, label);
        }
        assert!(visible_text(&screen, "Unavailable").is_none());
        assert_eq!(
            text(&screen, "Save and Switch"),
            text(&empty, "Save and Switch"),
            "输入长路径不应移动确认按钮"
        );
        for (action, tag) in [
            ("Dock Right", "review"),
            ("Maximize", "side"),
            ("Restore", "max"),
            ("Dock Bottom", "return"),
        ] {
            press(width, &mut frame, &mut app, action, Some(&shot(tag)));
            assert!(!target.exists());
        }
        press(width, &mut frame, &mut app, "Save and Switch", None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("copy-after-{width}.png"))),
        );
        text(&screen, "Standalone");
        assert!(!app.state.can_undo() && !app.state.is_dirty());
        assert_eq!(app.state.scenes().len(), 4);
        let reopened = EditorState::open(&target).unwrap();
        assert_eq!(
            reopened.world().world_data(),
            app.state.world().world_data()
        );
        assert_eq!(
            app.state.project_root().unwrap().canonicalize().unwrap(),
            target.canonicalize().unwrap()
        );
        for file in [
            "Plugins/behaviors.dll",
            "Plugins/behaviors.json",
            "Prefabs/Pillar.prefab.json",
            "Resources/Fox.bin",
            "Scripts/Jumper.lua.meta",
        ] {
            assert_eq!(
                fs::read(root.join(file)).unwrap(),
                fs::read(target.join(file)).unwrap(),
                "{file}"
            );
        }
        assert!(app.state.play(Default::default()).is_err());
    }
}
