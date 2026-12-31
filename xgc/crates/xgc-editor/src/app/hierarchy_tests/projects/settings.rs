//! 工程设置使用真实页签和独立工程，所有写入落在临时目录。
use super::{click, egui, enter, fs, load_project, static_project, text, EditorState, HierarchyUi};

mod options;

fn edit(ui: &mut HierarchyUi<'_>) {
    for label in ["Window", "Project Settings", "Edit Settings"] {
        click(ui, label);
    }
}

#[test]
fn project_settings_save_graphics_without_touching_scene_history_or_game_id() {
    let project = static_project();
    let path = project.0.join("project.xgc");
    let scene = project.0.join("showcase.json");
    let original = fs::read(&scene).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    click(&mut ui, "Entity");
    let before = load_project(&path).unwrap();
    let selected = ui.app.state.selected();
    edit(&mut ui);
    for label in ["Graphics", "ACES", "Off", "Quality", "Automatic", "Low"] {
        click(&mut ui, label);
    }
    assert_eq!(load_project(&path).unwrap(), before);
    click(&mut ui, "Save Project Settings");
    let mut expected = before;
    expected.render.tone_map = xgc_base::render_settings::ToneMapMode::Off;
    expected.quality.preset = Some(xgc_base::render_settings::QualityPreset::Low);
    assert_eq!(load_project(&path).unwrap(), expected);
    let reopened = EditorState::open(&project.0).unwrap();
    assert_eq!(reopened.project.unwrap().manifest(), &expected);
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(ui.app.state.selected(), selected);
    assert_eq!(fs::read(scene).unwrap(), original);
}

#[test]
fn project_settings_draft_blocks_close_and_export_and_survives_conflict() {
    let project = static_project();
    let path = project.0.join("project.xgc");
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1440);
    edit(&mut ui);
    click(&mut ui, "首帧");
    enter(&mut ui, "新名");
    click(&mut ui, "Hide");
    let out = super::super::unsaved::request_close(&mut ui);
    assert!(out.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::CancelClose));
    #[cfg(windows)]
    {
        click(&mut ui, "Export Game");
        text(
            &ui.frame(vec![]),
            "Save or cancel Project Settings changes first",
        );
        click(&mut ui, "Project Settings");
    }
    let mut other = load_project(&path).unwrap();
    other.name = "另一位作者".into();
    xgc_store::save_project(&path, &other).unwrap();
    let external = fs::read(&path).unwrap();
    click(&mut ui, "Save Project Settings");
    text(&ui.frame(vec![]), "Save Project Settings");
    text(
        &ui.frame(vec![]),
        "Project changed on disk. Reopen it before saving.",
    );
    assert_eq!(fs::read(&path).unwrap(), external);
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(&path).unwrap(), external);
}

#[test]
fn project_settings_scene_list_conflict_uses_english_and_keeps_the_draft() {
    let project = static_project();
    let path = project.0.join("project.xgc");
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    click(&mut ui, "Scenes");
    click(&mut ui, "Include");
    let mut other = load_project(&path).unwrap();
    other.name = "不应覆盖".into();
    xgc_store::save_project(&path, &other).unwrap();
    click(&mut ui, "Save Settings");
    let out = ui.frame(vec![]);
    text(&out, "Project changed on disk. Reopen it before saving.");
    text(&out, "Exclude");
    assert_eq!(load_project(&path).unwrap(), other);
}

#[test]
fn project_settings_reject_invalid_fields_preserve_ids_and_allow_a_retry() {
    use xgc_store::project::ProjectSettings;
    let project = static_project();
    let path = project.0.join("project.xgc");
    let mut session = EditorState::open(&project.0).unwrap().project.unwrap();
    let original = fs::read(&path).unwrap();
    let mut settings = ProjectSettings::from(session.manifest());
    for invalid in [
        ProjectSettings {
            name: " ".into(),
            ..settings.clone()
        },
        ProjectSettings {
            exposure: f32::NAN,
            ..settings.clone()
        },
        ProjectSettings {
            lod_bias: f32::INFINITY,
            ..settings.clone()
        },
        ProjectSettings {
            quality: xgc_base::render_settings::RenderQuality {
                msaa: Some(8),
                ..Default::default()
            },
            ..settings.clone()
        },
    ] {
        assert!(session.edit_settings(&invalid).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(ProjectSettings::from(session.manifest()), settings);
    }
    let mut other = EditorState::open(&project.0).unwrap();
    let allocated = other.spawn_entity("another window").unwrap();
    settings.name = "超新星 星の海 우주".into();
    settings.exposure = 0.25;
    settings.lod_bias = 0.5;
    settings.quality.msaa = Some(4);
    settings.quality.shadow_resolution = Some(512);
    settings.quality.lod_scale = Some(1.2);
    session.edit_settings(&settings).unwrap();
    let after = load_project(&path).unwrap();
    assert_eq!(ProjectSettings::from(&after), settings);
    assert_eq!(after.next_entity_id, allocated.raw() + 1);
    assert_eq!(after, *session.manifest());
}

#[test]
fn project_settings_rename_reopens_and_reset_layout_keeps_the_input() {
    let project = static_project();
    let path = project.0.join("project.xgc");
    let before = load_project(&path).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    edit(&mut ui);
    click(&mut ui, "首帧");
    enter(&mut ui, "测试");
    for label in ["Window", "Reset Layout", "Window", "Project Settings"] {
        click(&mut ui, label);
    }
    assert_eq!(load_project(&path).unwrap(), before);
    click(&mut ui, "Save Project Settings");
    let mut expected = before;
    expected.name = load_project(&path).unwrap().name;
    assert!(expected.name.contains("测试"));
    assert_eq!(
        EditorState::open(&project.0)
            .unwrap()
            .project
            .unwrap()
            .manifest(),
        &expected
    );
    assert!(ui.app.window_title().contains(&expected.name));
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn project_settings_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let original = fs::read(root.join("project.xgc")).unwrap();
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        for (label, stage) in [
            ("Window", None),
            ("Project Settings", None),
            ("Edit Settings", Some("read")),
            ("Graphics", Some("name")),
            ("Quality", Some("graphics")),
            ("Dock Right", Some("quality")),
            ("Graphics", Some("right")),
            ("ACES", Some("graphics-right")),
            ("Off", None),
            ("Show Inspector", None),
            ("Settings draft", Some("hidden")),
            ("Cancel", Some("recovered")),
        ] {
            let shot = stage.map(|s| out.join(format!("{s}-{width}.png")));
            press(width, &mut frame, &mut app, label, shot.as_deref());
        }
        assert!(app.windows.pending_change().is_none());
        assert_eq!(app.state.world().world_data(), before);
    }
    assert_eq!(fs::read(root.join("project.xgc")).unwrap(), original);
}

#[test]
#[ignore = "需要 GPU、XGC_PLAYER 及同目录 xgc，比较编辑器与源码、整包播放器"]
fn project_settings_images_match_player_and_pack() {
    use super::super::{
        game::pixels,
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, process::Command};
    let player = PathBuf::from(std::env::var_os("XGC_PLAYER").unwrap());
    let cli = player.with_file_name(format!("xgc{}", std::env::consts::EXE_SUFFIX));
    let project = static_project();
    let tmp = super::Scratch::new();
    xgc_store::save_world(
        &project.0.join("showcase.json"),
        &EditorState::demo().world().world_data(),
    )
    .unwrap();
    let mut app = EditorApp::new(EditorState::open(&project.0).unwrap(), Default::default());
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    for label in [
        "Window",
        "Game",
        "Window",
        "Project Settings",
        "Edit Settings",
        "Graphics",
    ] {
        press(1280, &mut frame, &mut app, label, None);
    }
    let before = pixels(&app);
    for label in ["ACES", "Off", "Quality", "Automatic", "Low"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    assert_eq!(before, pixels(&app));
    press(1280, &mut frame, &mut app, "Save Project Settings", None);
    frame(&mut app, vec![], None);
    let saved = pixels(&app);
    let difference = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| x != y)
            .count()
    };
    let changed = difference(&before, &saved);
    assert!(changed > 100);
    println!("保存前后 {changed} 像素变化");
    let pack = tmp.0.join("package");
    let output = Command::new(cli)
        .arg("pack")
        .arg(&project.0)
        .arg(&pack)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let input = tmp.0.join("input.txt");
    fs::write(&input, "frames 1\n").unwrap();
    for (name, root) in [("source", &project.0), ("packed", &pack)] {
        let replay = tmp.0.join(name);
        let output = Command::new(&player)
            .arg(root)
            .args(["1", "--replay"])
            .arg(&input)
            .arg(&replay)
            .args(["--capture", "1"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let png = fs::read(replay.join("frame-1.png")).unwrap();
        let data = eframe::icon_data::from_png_bytes(&png).unwrap().rgba;
        assert_eq!(data.len(), saved.len());
        let diff = difference(&saved, &data);
        println!("{name} 与 Game 相差 {diff} 像素");
        assert_eq!(diff, 0);
    }
}

#[test]
fn project_settings_hidden_drafts_are_distinct_from_a_saved_scene() {
    let project = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    let before = fs::read(project.0.join("project.xgc")).unwrap();
    edit(&mut ui);
    for label in ["Graphics", "ACES", "Off", "Hide"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Scene clean");
    click(&mut ui, "Settings draft");
    text(&ui.frame(vec![]), "Off");
    for label in ["Scenes", "Include", "Hide", "Scene List draft"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Exclude");
    for label in ["Cancel", "Settings draft", "Cancel"] {
        click(&mut ui, label);
    }
    assert!(!ui.app.state.is_dirty());
    assert!(ui.app.windows.pending_change().is_none());
    text(&ui.frame(vec![]), "No changes");
    assert_eq!(before, fs::read(project.0.join("project.xgc")).unwrap());
}

#[test]
fn settings_guard_delayed_save_cannot_replace_another_projects_defaults() {
    let original = static_project();
    let other = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&original.0).unwrap(), 1440);
    edit(&mut ui);
    click(&mut ui, "首帧");
    enter(&mut ui, "Stale Draft");
    assert!(ui.app.windows.pending_settings());
    // 模拟保存事件延迟到同名工程重新载入后。两个会话的选项原值相同。
    let path = other.0.join("project.xgc");
    let before = load_project(&path).unwrap();
    ui.app.state = EditorState::open(&other.0).unwrap();
    click(&mut ui, "Save Project Settings");
    assert_eq!(
        load_project(&path).unwrap().name,
        before.name,
        "过期的设置草稿改写了另一工程"
    );
    assert!(ui.app.windows.pending_settings());
}
