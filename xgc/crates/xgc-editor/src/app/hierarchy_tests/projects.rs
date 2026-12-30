//! 从可见按钮开始制作两关，不修改清单或场景文档。
use super::{egui, text, unsaved::click, visible_text, EditorState, HierarchyUi};
use crate::{app::first_frame_tests::static_project, scratch::Scratch};
use std::{fs, path::Path};
use xgc_store::load_project;

fn blank() -> HierarchyUi<'static> {
    HierarchyUi::with_state(EditorState::demo(), 1280)
}

fn enter(ui: &mut HierarchyUi<'_>, value: &str) {
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Text(value.to_string())]);
}

fn form(ui: &mut HierarchyUi<'_>, root: &Path) {
    click(ui, "Project");
    text(&ui.frame(vec![]), "New Project");
    enter(ui, root.to_str().unwrap());
}

mod browser;
#[cfg(windows)]
mod build;
mod collect;
mod copy;
mod creation;
mod docking;
mod feedback;
mod gizmos;
mod import;
mod occlusion;
mod order;
mod overflow;
pub(super) mod panels;
mod recent;
mod settings;
mod templates;
mod windows;

#[test]
fn new_project_controls_reach_lua_and_follow_author_edits() {
    use egui::Key::{Space, A, D, J, S, W};

    let tmp = Scratch::new();
    let root = tmp.0.join("试走");
    let mut ui = blank();
    form(&mut ui, &root);
    click(&mut ui, "Create Project");
    fs::write(
        root.join("Scripts/Walk.lua"),
        r#"function update(ctx)
            set_pos(ctx, axis(ctx, "MoveX"), action_pressed(ctx, "Jump") and 1 or 0, axis(ctx, "MoveY"))
        end"#,
    )
    .unwrap();
    click(&mut ui, "Entity");
    let id = ui.app.state.entities()[0].id;
    ui.app.state.add_component(id, "script.lua").unwrap();
    click(&mut ui, "Add Script");
    click(&mut ui, "Refresh");
    click(&mut ui, "Scripts/Walk.lua");
    click(&mut ui, "Apply Script");
    click(&mut ui, "Save");
    let file = root.join("project.xgc");
    let manifest = fs::read(&file).unwrap();
    let sample = |keys: &[egui::Key]| {
        let mut state = EditorState::open(&root).unwrap();
        state.play(Default::default()).unwrap();
        let mut input = xgc_host::window::WindowInput::default();
        for key in keys {
            input.replay_key(*key, true);
        }
        state
            .advance_play_with_io(
                std::time::Duration::from_millis(17),
                Some(&mut input),
                |_, _| {},
            )
            .unwrap();
        let world = state.world();
        world
            .get::<xgc_world::Transform>(world.key(id).unwrap())
            .unwrap()
            .position
    };
    assert_eq!(sample(&[D, W, Space]), [1., 1., 1.]);
    assert_eq!(sample(&[A, S]), [-1., 0., -1.]);
    let input = root.join("input.ron");
    let edited = fs::read_to_string(&input)
        .unwrap()
        .replace("Key(Space)", "Key(KeyJ)");
    fs::write(&input, &edited).unwrap();
    assert_eq!(sample(&[Space]), [0.; 3]);
    assert_eq!(sample(&[J]), [0., 1., 0.]);
    assert_eq!(fs::read(file).unwrap(), manifest);
    assert_eq!(fs::read_to_string(input).unwrap(), edited);
}

#[test]
fn build_two_scenes_change_order_and_reopen_by_explicit_entry() {
    let tmp = Scratch::new();
    let root = tmp.0.join("跳台 试作");
    fs::create_dir(&root).unwrap();
    let mut ui = blank();
    form(&mut ui, &root);
    click(&mut ui, "Main");
    enter(&mut ui, "跳台关");
    click(&mut ui, "Create Project");
    let file = root.join("project.xgc");
    assert_eq!(
        ui.app.state.project_name(),
        Some("跳台 试作"),
        "{:?}",
        ui.app.status
    );
    assert_eq!(ui.app.state.current_scene(), Some("scenes/跳台关.json"));
    assert!(load_project(&file).unwrap().native_plugins.is_empty());
    assert!(ui.app.state.entities().is_empty());
    click(&mut ui, "Entity");
    click(&mut ui, "Save");
    let id = ui.app.state.entities()[0].id;
    click(&mut ui, "Scenes");
    enter(&mut ui, "通关 画面");
    click(&mut ui, "Save and Add");
    click(&mut ui, "通关 画面");
    click(&mut ui, "Entity");
    click(&mut ui, "Save");
    let second = ui.app.state.entities()[0].id;
    assert_ne!(second, id);
    click(&mut ui, "Scenes");
    click(&mut ui, "Down");
    click(&mut ui, "Save Settings");
    let manifest = load_project(&file).unwrap();
    assert_eq!(
        manifest.scene_catalog.build_order,
        ["scenes/通关 画面.json", "scenes/跳台关.json"]
    );
    assert_eq!(EditorState::open(&root).unwrap().entities()[0].id, id);
    click(&mut ui, "Scenes");
    click(&mut ui, "Set Startup");
    click(&mut ui, "Save Settings");
    let mut reopened = EditorState::open(&file).unwrap();
    assert_eq!(reopened.current_scene(), Some("scenes/通关 画面.json"));
    assert_eq!(reopened.entities()[0].id, second);
    reopened.play(Default::default()).unwrap();
    reopened.stop();
    assert_eq!(
        load_project(&file).unwrap().scene_catalog.build_order,
        manifest.scene_catalog.build_order
    );
}

#[test]
fn existing_files_and_draft_survive_create_or_import_errors() {
    let tmp = Scratch::new();
    let root = tmp.0.join("已有 内容");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("用户.txt"), "保留").unwrap();
    let mut ui = blank();
    form(&mut ui, &root);
    click(&mut ui, "Create Project");
    assert!(ui.app.prompt.is_none());
    text(
        &ui.frame(vec![]),
        "Choose a new or empty folder. Links and existing files are protected.",
    );
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    click(&mut ui, "Cancel");
    click(&mut ui, "Entity");
    let world = ui.app.state.world().world_data();
    click(&mut ui, "Project");
    click(&mut ui, "Open Project");
    enter(&mut ui, root.to_str().unwrap());
    click(&mut ui, "Open");
    if visible_text(&ui.frame(vec![]), "Discard and Open").is_some() {
        click(&mut ui, "Discard and Open");
    }
    assert_eq!(ui.app.state.world().world_data(), world);
    assert!(ui.app.state.is_dirty());
    assert_eq!(fs::read(root.join("用户.txt")).unwrap(), "保留".as_bytes());
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn import_copy_and_relocate_a_recent_project_without_rewriting_it() {
    let project = static_project();
    let root = &project.0;
    let original = fs::read(root.join("project.xgc")).unwrap();
    let mut ui = blank();
    click(&mut ui, "Project");
    click(&mut ui, "Open Project");
    enter(&mut ui, root.join("project.xgc").to_str().unwrap());
    click(&mut ui, "Open");
    assert_eq!(ui.app.state.project_name(), Some("首帧"));
    let tmp = Scratch::new();
    let dest = tmp.0.join("移动 后");
    fs::create_dir(&dest).unwrap();
    for name in ["project.xgc", "showcase.json", "empty.json"] {
        fs::rename(root.join(name), dest.join(name)).unwrap();
    }
    click(&mut ui, "Project");
    click(&mut ui, "Locate");
    enter(&mut ui, dest.to_str().unwrap());
    click(&mut ui, "Open");
    assert_eq!(
        ui.app.state.project_root().unwrap().canonicalize().unwrap(),
        dest.canonicalize().unwrap()
    );
    assert_eq!(fs::read(dest.join("project.xgc")).unwrap(), original);
    click(&mut ui, "Project");
    let output = ui.frame(vec![]);
    assert!(visible_text(&output, "Locate").is_none());
    text(&output, "移动 后");
}

#[test]
fn new_scene_conflicts_do_not_touch_unregistered_files_or_drop_history() {
    let project = static_project();
    let root = &project.0;
    let mut ui = HierarchyUi::with_state(EditorState::open(root).unwrap(), 1280);
    click(&mut ui, "Entity");
    let world = ui.app.state.world().world_data();
    let manifest = fs::read(root.join("project.xgc")).unwrap();
    fs::create_dir(root.join("scenes")).unwrap();
    fs::write(root.join("scenes/保留.json"), b"mine").unwrap();
    click(&mut ui, "Scenes");
    enter(&mut ui, "保留");
    click(&mut ui, "Save and Add");
    assert!(ui.app.prompt.is_none());
    text(&ui.frame(vec![]), "Save and Add");
    assert_eq!(fs::read(root.join("scenes/保留.json")).unwrap(), b"mine");
    click(&mut ui, "Cancel");
    click(&mut ui, "Scenes");
    enter(&mut ui, "冲突");
    let mut changed = load_project(&root.join("project.xgc")).unwrap();
    changed.name = "另一个窗口".into();
    xgc_store::save_project(&root.join("project.xgc"), &changed).unwrap();
    click(&mut ui, "Save and Add");
    assert!(ui.app.prompt.is_none());
    text(&ui.frame(vec![]), "Save and Add");
    assert!(!root.join("scenes/冲突.json").exists());
    assert_ne!(fs::read(root.join("project.xgc")).unwrap(), manifest);
    assert_eq!(load_project(&root.join("project.xgc")).unwrap(), changed);
    assert_eq!(ui.app.state.world().world_data(), world);
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
}

#[test]
fn sample_and_recent_list_survive_restart_and_do_not_inherit_a_draft() {
    let tmp = Scratch::new();
    let root = tmp.0.join("示例 关卡");
    let list = tmp.0.join("用户设置/recent-projects.txt");
    let mut ui = blank();
    ui.app.recent = xgc_store::project::RecentProjects::at(list.clone());
    form(&mut ui, &root);
    click(&mut ui, "Sample");
    text(&ui.frame(vec![]), "Edit controls in input.ron.");
    click(&mut ui, "Create Project");
    assert_eq!(ui.app.state.entities().len(), 2);
    assert_eq!(
        load_project(&root.join("project.xgc"))
            .unwrap()
            .input
            .as_deref(),
        Some("input.ron")
    );
    assert!(root.join("input.ron").is_file());
    assert_eq!(ui.app.state.current_scene(), Some("scenes/Main.json"));
    assert!(ui
        .app
        .state
        .project
        .as_ref()
        .unwrap()
        .manifest()
        .native_plugins
        .is_empty());
    assert!(!root.join("Plugins").exists());
    let mut other = blank();
    other.app.recent = xgc_store::project::RecentProjects::at(list.clone());
    assert_eq!(other.app.recent.roots().len(), 1);
    let target = tmp.0.join("另一个项目");
    form(&mut other, &target);
    click(&mut other, "Create Project");
    click(&mut ui, "Entity");
    let before = ui.app.state.world().world_data();
    form(&mut ui, &tmp.0.join("取消的项目"));
    click(&mut ui, "Create Project");
    click(&mut ui, "Cancel");
    assert!(!tmp.0.join("取消的项目").exists());
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(ui.app.state.is_dirty());
    click(&mut ui, "Project");
    click(&mut ui, "Open Project");
    enter(&mut ui, target.to_str().unwrap());
    click(&mut ui, "Open");
    click(&mut ui, "Save and Open");
    assert!(ui.app.state.entities().is_empty());
    assert!(!ui.app.state.can_undo());
    assert_eq!(
        EditorState::open(&root).unwrap().world().world_data(),
        before
    );
    let recent = xgc_store::project::RecentProjects::at(list.clone());
    let expected = [&target, &root].map(|path| super::expected_project_path(path));
    assert_eq!(recent.roots(), expected);
    let mut reopened = blank();
    reopened.app.recent = recent;
    click(&mut reopened, "Project");
    click(&mut reopened, "Open Recent");
    assert_eq!(reopened.app.state.project_name(), Some("另一个项目"));
    assert_eq!(
        xgc_store::project::RecentProjects::at(list).roots(),
        expected
    );
}

#[test]
fn scene_limits_and_other_sessions_id_reservations_are_preserved() {
    let tmp = Scratch::new();
    let root = tmp.0.join("边界验证");
    let mut ui = blank();
    form(&mut ui, &root);
    click(&mut ui, "Create Project");
    let original = fs::read(root.join("project.xgc")).unwrap();
    let entry = "scenes/Main.json";
    let session = ui.app.state.project.as_mut().unwrap();
    for name in [
        "../outside",
        r"sub\level",
        "CON",
        "main",
        "a.prefab.json",
        "..",
        "a:stream",
    ] {
        assert!(
            session
                .edit_scenes(entry, &[entry.into()], Some(name))
                .is_err(),
            "{name}"
        );
    }
    assert_eq!(fs::read(root.join("project.xgc")).unwrap(), original);
    assert_eq!(fs::read_dir(root.join("scenes")).unwrap().count(), 1);
    let mut other = EditorState::open(&root).unwrap();
    let id = other.spawn_entity("外部实体").unwrap();
    let mut nested = blank();
    form(&mut nested, &root.join("嵌套"));
    click(&mut nested, "Create Project");
    assert!(!root.join("嵌套").exists());
    click(&mut ui, "Scenes");
    click(&mut ui, "Exclude");
    click(&mut ui, "Save Settings");
    let manifest = load_project(&root.join("project.xgc")).unwrap();
    assert_eq!(manifest.next_entity_id, id.raw() + 1);
    assert!(manifest.scene_catalog.build_order.is_empty());
    assert_eq!(manifest.scene_catalog.entry_scene, entry);
    click(&mut ui, "Scenes");
    click(&mut ui, "Include");
    click(&mut ui, "Cancel");
    assert_eq!(load_project(&root.join("project.xgc")).unwrap(), manifest);
    click(&mut ui, "Scenes");
    click(&mut ui, "Include");
    click(&mut ui, "Save Settings");
    assert_eq!(
        load_project(&root.join("project.xgc"))
            .unwrap()
            .scene_catalog
            .build_order,
        [entry]
    );
}

#[test]
#[ignore = "需要 GPU 和已准备的 XGC_SAVE_PROJECT，用 XGC_CREATE_OUTPUT 指定新工程的父目录"]
fn project_workflow_at_three_widths() {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::env::var_os("XGC_WINDOWS_OUTPUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("xgc-projects"));
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let dir = Scratch::new();
        let target = std::env::var_os("XGC_CREATE_OUTPUT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| dir.0.clone())
            .join(format!("跳台 试作 {width}"));
        fs::create_dir(&target).unwrap();
        let state = EditorState::load(&root, false).unwrap();
        let mut app = super::EditorApp::new(state, Default::default());
        app.remember_project(None);
        let mut frame = super::gpu::frames_at(width, height, std::time::Instant::now);
        let mut press = |app: &mut super::EditorApp<'_>,
                         label: &str,
                         shot: Option<&str>,
                         input: Option<&str>| {
            frame(app, vec![], None);
            frame(app, vec![], None);
            if let Some(value) = input {
                frame(app, vec![egui::Event::Text(value.into())], None);
            }
            let path = shot.map(|name| out.join(format!("{name}-{width}.png")));
            let (output, _) = frame(app, vec![], path.as_deref());
            let pos = text(&output, label);
            assert!(
                pos.y < height as f32 && pos.x < width as f32,
                "{label} 被裁切"
            );
            frame(app, vec![egui::Event::PointerMoved(pos)], None);
            for pressed in [true, false] {
                frame(
                    app,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    None,
                );
            }
        };
        // 各步均由按钮和文本输入驱动，输入期间不访问模板工程的作者入口。
        press(&mut app, "Project", Some("source"), None);
        press(&mut app, "Main", None, Some(target.to_str().unwrap()));
        press(&mut app, "Create Project", Some("create"), Some("跳台关"));
        assert_eq!(
            app.state.project_name(),
            target.file_name().unwrap().to_str()
        );
        press(&mut app, "Entity", None, None);
        press(&mut app, "Save", None, None);
        press(&mut app, "Scenes", None, None);
        press(&mut app, "Save and Add", Some("add"), Some("通关 画面"));
        press(&mut app, "通关 画面", None, None);
        press(&mut app, "Entity", None, None);
        press(&mut app, "Save", None, None);
        press(&mut app, "Scenes", None, None);
        press(&mut app, "Down", None, None);
        press(&mut app, "Save Settings", Some("order"), None);
        press(&mut app, "Play", None, None);
        assert!(app.state.is_playing());
        press(&mut app, "Stop", Some("play"), None);
        assert!(!app.state.is_playing());
        let state = EditorState::open(&target).unwrap();
        assert_eq!(state.current_scene(), Some("scenes/跳台关.json"));
        assert_eq!(
            state.project.unwrap().manifest().scene_catalog.build_order,
            ["scenes/通关 画面.json", "scenes/跳台关.json"]
        );
    }
}

#[test]
fn dropping_a_folder_shows_the_destination_before_creating_it() {
    let tmp = Scratch::new();
    let root = tmp.0.join("很长的工程文件夹路径".repeat(5));
    fs::create_dir(&root).unwrap();
    let target = root.join("我的游戏 第三关");
    fs::create_dir(&target).unwrap();
    let mut ui = blank();
    click(&mut ui, "Project");
    ui.input(egui::RawInput {
        dropped_files: vec![egui::DroppedFile {
            path: Some(target.clone()),
            ..Default::default()
        }],
        ..Default::default()
    });
    text(&ui.frame(vec![]), "我的游戏 第三关");
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    click(&mut ui, "Create Project");
    assert_eq!(ui.app.state.project_name(), Some("我的游戏 第三关"));
}
