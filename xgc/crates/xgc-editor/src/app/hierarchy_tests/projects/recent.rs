//! 最近工程在不同编辑器间共享，旧面板不应授权打开已被替换的目录。
use super::*;
use xgc_store::project::RecentProjects;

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

#[test]
fn project_guard_same_startup_name_cannot_redirect_save_and_open() {
    let source = static_project();
    let scene = source.0.join("showcase.json");
    let tmp = Scratch::new();
    let target = tmp.0.join("重定向");
    xgc_store::ProjectSession::create(&target, "Main", &xgc_world::World::new(), &[]).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&source.0).unwrap(), 1280);
    ui.app.recent.remember(&target, None).unwrap();
    click(&mut ui, "Entity");
    let before = fs::read(&scene).unwrap();
    click(&mut ui, "Project");
    click(&mut ui, "Open Recent");
    ui.frame(vec![]);
    text(&ui.frame(vec![]), "Save and Open");
    let file = target.join("project.xgc");
    let mut manifest = load_project(&file).unwrap();
    let row = &mut manifest.scene_catalog.files[0];
    fs::copy(target.join(&row.world), target.join("Other.json")).unwrap();
    row.world = "Other.json".into();
    xgc_store::save_project(&file, &manifest).unwrap();
    click(&mut ui, "Save and Open");
    assert!(
        fs::read(&scene).unwrap() == before,
        "入口名称没变但对应的世界已经更换，仍保存了原工程"
    );
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
}

#[test]
fn project_guard_pin_requires_the_listed_identity() {
    let tmp = Scratch::new();
    let root = tmp.0.join("同名");
    let create =
        || xgc_store::ProjectSession::create(&root, "Main", &xgc_world::World::new(), &[]).unwrap();
    create();
    let mut ui = blank();
    let history = tmp.0.join("recent.txt");
    ui.app.recent = RecentProjects::at(history.clone());
    ui.app.recent.remember(&root, None).unwrap();
    let before = fs::read(&history).unwrap();
    click(&mut ui, "Project");
    text(&ui.frame(vec![]), "Pin");
    fs::rename(&root, tmp.0.join("旧址")).unwrap();
    create();
    click(&mut ui, "Pin");
    assert!(!ui.app.recent.is_pinned(&root), "旧列表固定了原址的新工程");
    assert_eq!(fs::read(&history).unwrap(), before);
    click(&mut ui, "Refresh");
    click(&mut ui, "Pin");
    assert!(RecentProjects::at(history).is_pinned(&root));
}

#[test]
fn project_guard_locate_cannot_evict_a_restored_project() {
    let tmp = Scratch::new();
    let missing = tmp.0.join("原址");
    let moved = tmp.0.join("新址");
    xgc_store::ProjectSession::create(&moved, "Main", &xgc_world::World::new(), &[]).unwrap();
    let mut ui = blank();
    let history = tmp.0.join("recent.txt");
    ui.app.recent = RecentProjects::at(history.clone());
    ui.app.recent.remember(&missing, None).unwrap();
    ui.app.recent.set_pinned(&missing, true).unwrap();
    let before = fs::read(&history).unwrap();
    click(&mut ui, "Project");
    click(&mut ui, "Locate");
    enter(&mut ui, moved.to_str().unwrap());
    xgc_store::ProjectSession::create(&missing, "Main", &xgc_world::World::new(), &[]).unwrap();
    click(&mut ui, "Open");
    assert!(
        ui.app.state.project_name().is_none(),
        "重定位挪走了恢复工程的固定项"
    );
    assert_eq!(fs::read(&history).unwrap(), before);
    assert!(ui.app.recent.is_pinned(&missing));
}
