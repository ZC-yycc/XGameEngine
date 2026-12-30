//! 最近工程在不同编辑器间共享，旧面板不应授权打开已被替换的目录。
use super::*;
use xgc_store::project::RecentProjects;

#[test]
fn failed_history_update_keeps_the_last_persisted_order() {
    let tmp = Scratch::new();
    let list = tmp.0.join("recent-projects.txt");
    let mut recent = RecentProjects::at(list.clone());
    recent.remember(&tmp.0.join("第一个"), None).unwrap();
    let before = recent.roots().to_owned();
    let original = fs::read(&list).unwrap();
    fs::remove_file(list.with_extension("lock")).unwrap();
    fs::create_dir(list.with_extension("lock")).unwrap();
    assert!(recent.remember(&tmp.0.join("第二个"), None).is_err());
    assert_eq!(original, fs::read(&list).unwrap());
    assert_eq!(recent.roots(), before, "写入失败后内存历史已漂移");
}

#[test]
fn changed_recent_identity_cannot_save_the_original_or_open_the_replacement() {
    let source = static_project();
    let scene = source.0.join("showcase.json");
    let original = fs::read(&scene).unwrap();
    let tmp = Scratch::new();
    let target = tmp.0.join("游戏");
    xgc_store::ProjectSession::create(&target, "Main", &xgc_world::World::new(), &[]).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&source.0).unwrap(), 1280);
    ui.app.recent.remember(&target, None).unwrap();
    click(&mut ui, "Entity");
    click(&mut ui, "Project");
    click(&mut ui, "Open Recent");
    ui.frame(vec![]);
    text(&ui.frame(vec![]), "Save and Open");
    fs::rename(&target, tmp.0.join("旧游戏")).unwrap();
    xgc_store::ProjectSession::create(&target, "Main", &xgc_world::World::new(), &[]).unwrap();
    click(&mut ui, "Save and Open");
    assert!(
        original == fs::read(&scene).unwrap(),
        "历史路径的工程身份改变后仍保存了原场景"
    );
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(ui.app.state.project_name(), Some("首帧"));
}

#[test]
fn recent_panel_exposes_search_pinning_and_source_kind() {
    let source = static_project();
    fs::write(source.0.join("project.xgc.in"), b"").unwrap();
    fs::write(source.0.join("files.txt"), b"").unwrap();
    let mut ui = blank();
    ui.app.recent.remember(&source.0, None).unwrap();
    click(&mut ui, "Project");
    let screen = ui.frame(vec![]);
    for label in ["Find projects", "Pin", "Source project"] {
        text(&screen, label);
    }
}

// 按路径定位而非列表序号，另一进程调整顺序后旧窗口仍只改目标项。
#[test]
fn pins_merge_across_sessions_follow_relocation_and_outlive_the_recent_limit() {
    let tmp = Scratch::new();
    let list = tmp.0.join("recent-projects.txt");
    let a = tmp.0.join("一");
    let b = tmp.0.join("二");
    let moved = tmp.0.join("新位置");
    let mut first = RecentProjects::at(list.clone());
    first.remember(&a, None).unwrap();
    first.remember(&b, None).unwrap();
    let mut second = RecentProjects::at(list.clone());
    first.set_pinned(&a, true).unwrap();
    second.set_pinned(&b, true).unwrap();
    assert!(second.is_pinned(&a) && second.is_pinned(&b));
    first.remember(&moved, Some(&a)).unwrap();
    assert!(first.is_pinned(&moved) && first.is_pinned(&b));
    assert!(second.set_pinned(&a, false).is_err());
    for i in 0..15 {
        second
            .remember(&tmp.0.join(format!("游戏{i}")), None)
            .unwrap();
    }
    let mut restored = RecentProjects::at(list.clone());
    assert_eq!(restored.roots().len(), 12);
    assert!(!restored.roots().contains(&a));
    assert!(restored.is_pinned(&moved) && restored.is_pinned(&b));
    restored.set_pinned(&b, false).unwrap();
    let restored = RecentProjects::at(list);
    assert_eq!(restored.roots()[0], moved);
    assert!(restored.is_pinned(&moved) && !restored.is_pinned(&b));
    assert_eq!(restored.roots().len(), 11);
}

#[test]
fn filter_and_pin_target_only_the_matching_root_and_refresh_missing_rows() {
    let tmp = Scratch::new();
    let list = tmp.0.join("recent-projects.txt");
    let roots = ["Alpha", "Bravo"].map(|parent| {
        let root = tmp.0.join(parent).join("一个游戏");
        fs::create_dir(root.parent().unwrap()).unwrap();
        xgc_store::ProjectSession::create(&root, "Main", &xgc_world::World::new(), &[]).unwrap();
        root
    });
    let mut ui = blank();
    ui.app.recent = RecentProjects::at(list.clone());
    for path in &roots {
        ui.app.recent.remember(path, None).unwrap();
    }
    click(&mut ui, "Project");
    click(&mut ui, "Find projects");
    enter(&mut ui, "AlPhA");
    click(&mut ui, "Pin");
    assert!(RecentProjects::at(list.clone()).is_pinned(&roots[0]));
    assert!(!ui.app.recent.is_pinned(&roots[1]));
    let moved = tmp.0.join("已移动");
    fs::rename(&roots[0], &moved).unwrap();
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "Missing");
    click(&mut ui, "Locate");
    enter(&mut ui, moved.to_str().unwrap());
    click(&mut ui, "Open");
    assert_eq!(
        ui.app.state.project_root().unwrap().canonicalize().unwrap(),
        moved.canonicalize().unwrap()
    );
    let after = RecentProjects::at(list);
    assert_eq!(after.roots().len(), 2);
    assert!(after.is_pinned(&super::super::expected_project_path(&moved)));
    assert_eq!(after.roots()[1], roots[1]);
}

#[test]
#[ignore = "需要 GPU 和只读 XGC_SAVE_PROJECT，检查同名来源、移动、持久化和确认前换源"]
fn recent_sources_three_sizes() {
    use super::super::gpu::{frames_at, press};
    use crate::app::EditorApp;
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let output = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = Scratch::new();
        let standalone = tmp.0.join("Alpha").join("XGame");
        let build = tmp.0.join("Beta").join("XGame");
        let missing = tmp.0.join("Moved").join("XGame");
        for path in [&standalone, &build] {
            fs::create_dir(path.parent().unwrap()).unwrap();
            xgc_store::ProjectSession::create(path, "首场景", &xgc_world::World::new(), &[])
                .unwrap();
        }
        for name in ["Open-Editor.cmd", "release.json"] {
            fs::write(build.parent().unwrap().join(name), b"").unwrap();
        }
        let history = tmp.0.join("recent-projects.txt");
        let mut app = EditorApp::new(EditorState::demo(), Default::default());
        app.recent = RecentProjects::at(history.clone());
        for path in [&missing, &standalone, &build, &root] {
            app.recent.remember(path, None).unwrap();
        }
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let shot = |name: &str| output.join(format!("recent-{name}-{width}.png"));
        press(width, &mut frame, &mut app, "Project", None);
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("all"))).0;
        for label in ["Source project", "Build copy", "Standalone"] {
            text(&screen, label);
        }
        for path in [&root, &build, &standalone] {
            let identity = load_project(&path.join("project.xgc")).unwrap().game_id;
            text(&screen, &identity.as_str()[..8]);
        }
        press(width, &mut frame, &mut app, "Find projects", None);
        frame(&mut app, vec![egui::Event::Text("alpha".into())], None);
        press(width, &mut frame, &mut app, "Pin", Some(&shot("filter")));
        assert!(RecentProjects::at(history).is_pinned(&standalone));
        press(width, &mut frame, &mut app, "Dock Right", None);
        press(width, &mut frame, &mut app, "Maximize", Some(&shot("side")));
        press(width, &mut frame, &mut app, "Restore", Some(&shot("max")));
        fs::rename(&standalone, tmp.0.join("Original")).unwrap();
        xgc_store::ProjectSession::create(&standalone, "首场景", &xgc_world::World::new(), &[])
            .unwrap();
        press(width, &mut frame, &mut app, "Open Recent", None);
        assert!(app.state.project_name().is_none());
        press(
            width,
            &mut frame,
            &mut app,
            "Refresh",
            Some(&shot("blocked")),
        );
        let identity = load_project(&standalone.join("project.xgc"))
            .unwrap()
            .game_id;
        text(
            &frame(&mut app, vec![], Some(&shot("refreshed"))).0,
            &identity.as_str()[..8],
        );
        press(width, &mut frame, &mut app, "Open Recent", None);
        assert_eq!(
            app.state.project_root().unwrap().canonicalize().unwrap(),
            standalone.canonicalize().unwrap()
        );
    }
}
