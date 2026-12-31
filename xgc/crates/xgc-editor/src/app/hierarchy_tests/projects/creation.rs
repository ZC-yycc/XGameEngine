//! 新建目标无效或在确认期间被占用，都不能触发对原场景的保存。
use super::*;

fn blocked_creation(late: bool) {
    let source = static_project();
    let scene = source.0.join("showcase.json");
    let original = fs::read(&scene).unwrap();
    let tmp = Scratch::new();
    let target = tmp.0.join("独立 工程");
    fs::create_dir(&target).unwrap();
    let occupy = || fs::write(target.join("用户.txt"), "保留").unwrap();
    if !late {
        occupy();
    }
    let mut ui = HierarchyUi::with_state(EditorState::open(&source.0).unwrap(), 1280);
    click(&mut ui, "Entity");
    let draft = ui.app.state.world().world_data();
    form(&mut ui, &target);
    click(&mut ui, "Create Project");
    ui.frame(vec![]);
    if late {
        text(&ui.frame(vec![]), "Save and Open");
        occupy();
    }
    if visible_text(&ui.frame(vec![]), "Save and Open").is_some() {
        click(&mut ui, "Save and Open");
    }
    assert!(
        fs::read(scene).unwrap() == original,
        "目标不可用时已误写原场景"
    );
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), draft);
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    assert_eq!(fs::read_to_string(target.join("用户.txt")).unwrap(), "保留");
    if late {
        ui.frame(vec![super::super::key(egui::Key::Escape)]);
        ui.frame(vec![]);
        assert!(ui.app.prompt.is_none());
    }
    let preserved = tmp.0.join("保留.txt");
    fs::rename(target.join("用户.txt"), &preserved).unwrap();
    click(&mut ui, "Recheck");
    text(&ui.frame(vec![]), "独立 工程");
    click(&mut ui, "Create Project");
    click(&mut ui, "Save and Open");
    assert_eq!(ui.app.state.project_name(), Some("独立 工程"));
    assert_eq!(fs::read_to_string(preserved).unwrap(), "保留");
    assert_eq!(
        EditorState::open(&source.0).unwrap().world().world_data(),
        draft
    );
}

#[test]
fn occupied_destination_does_not_save_current_scene() {
    blocked_creation(false);
}

#[test]
fn destination_occupied_during_confirmation_preserves_draft() {
    blocked_creation(true);
}

#[test]
fn project_tools_stay_open_while_editing() {
    let mut ui = blank();
    click(&mut ui, "Project");
    assert!(ui.app.prompt.is_none(), "工程管理仍独占编辑器");
    click(&mut ui, "Entity");
    assert!(ui.app.state.is_dirty());
    text(&ui.frame(vec![]), "Browse");
}

#[test]
fn new_folder_in_a_selected_parent_survives_docking_and_reopening() {
    let tmp = Scratch::new();
    let parent = tmp.0.join("空白 目录");
    fs::create_dir(&parent).unwrap();
    let target = parent.join("跨语言 日本語");
    let mut ui = blank();
    form(&mut ui, &tmp.0);
    for label in ["Browse", "空白 目录", "New Project Here"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Enter the project name.");
    click(&mut ui, "Folder name");
    enter(&mut ui, "跨语言 日本語");
    for label in [
        "Dock Right",
        "Maximize",
        "Restore",
        "Close",
        "Window",
        "Project Manager",
    ] {
        click(&mut ui, label);
    }
    let screen = ui.frame(vec![]);
    text(&screen, "跨语言 日本語");
    text(&screen, "scenes/Main.json");
    text(&screen, "Final folder");
    assert!(!target.exists());
    click(&mut ui, "Create Project");
    assert_eq!(ui.app.state.project_name(), Some("跨语言 日本語"));
    assert_eq!(ui.app.state.current_scene(), Some("scenes/Main.json"));
    assert!(target.join("project.xgc").is_file());
}

#[test]
fn first_scene_and_absolute_path_are_checked_in_place() {
    let tmp = Scratch::new();
    let mut ui = blank();
    form(&mut ui, Path::new("Relative"));
    text(
        &ui.frame(vec![]),
        "Enter an absolute path or choose Browse.",
    );
    click(&mut ui, "Cancel");
    form(&mut ui, &tmp.0.join("missing").join("target"));
    text(
        &ui.frame(vec![]),
        "Choose an existing parent outside projects and releases. Check the folder name.",
    );
    click(&mut ui, "Cancel");
    form(&mut ui, &tmp.0.join("target"));
    click(&mut ui, "Main");
    enter(&mut ui, "../outside");
    text(
        &ui.frame(vec![]),
        "Enter a single scene name without folders or a prefab suffix.",
    );
    click(&mut ui, "Create Project");
    assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 0);
    assert!(ui.app.state.project_name().is_none());
}

#[test]
#[ignore = "需要 GPU 和 XGC_SAVE_PROJECT，检查三档工程表单、目录选择和错误恢复"]
fn project_folder_review_three_sizes() {
    use super::super::gpu::{frames_at, press};
    use crate::app::EditorApp;
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let output = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let dir = Scratch::new();
        let target = dir.0.join("制作 作品");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("作者.txt"), "保留").unwrap();
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        app.remember_project(None);
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let shot = |name: &str| output.join(format!("new-{name}-{width}.png"));
        press(width, &mut frame, &mut app, "Project", None);
        frame(&mut app, vec![], None);
        frame(
            &mut app,
            vec![egui::Event::Text(target.to_string_lossy().into_owned())],
            None,
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Create Project",
            Some(&shot("blocked")),
        );
        assert_eq!(fs::read_to_string(target.join("作者.txt")).unwrap(), "保留");
        press(width, &mut frame, &mut app, "Browse", None);
        press(width, &mut frame, &mut app, "Up", None);
        press(
            width,
            &mut frame,
            &mut app,
            "制作 作品",
            Some(&shot("picker")),
        );
        press(width, &mut frame, &mut app, "New Project Here", None);
        press(width, &mut frame, &mut app, "Folder name", None);
        frame(
            &mut app,
            vec![egui::Event::Text("银河 银河系".into())],
            None,
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Dock Right",
            Some(&shot("bottom")),
        );
        press(width, &mut frame, &mut app, "Maximize", Some(&shot("side")));
        press(width, &mut frame, &mut app, "Restore", Some(&shot("max")));
        press(width, &mut frame, &mut app, "Create Project", None);
        assert_eq!(app.state.project_name(), Some("银河 银河系"));
        assert!(target.join("银河 银河系/project.xgc").is_file());
        assert_eq!(fs::read_to_string(target.join("作者.txt")).unwrap(), "保留");
    }
}

#[test]
fn pasted_name_cannot_redirect_writes_and_is_retained_for_correction() {
    let tmp = Scratch::new();
    let mut ui = blank();
    form(&mut ui, &tmp.0);
    click(&mut ui, "Browse");
    click(&mut ui, "New Project Here");
    click(&mut ui, "Folder name");
    enter(&mut ui, "folder/Game");
    click(&mut ui, "Recheck");
    let screen = ui.frame(vec![]);
    text(&screen, "folder/Game");
    text(&screen, "Use a single folder name.");
    click(&mut ui, "Create Project");
    assert!(ui.app.state.project_name().is_none());
    assert_eq!(fs::read_dir(tmp.0.clone()).unwrap().count(), 0);
}

#[test]
fn project_guard_create_click_does_not_follow_a_dropped_destination() {
    let tmp = Scratch::new();
    let first = tmp.0.join("先前");
    let second = tmp.0.join("后来");
    let mut ui = blank();
    form(&mut ui, &first);
    let pos = text(&ui.frame(vec![]), "Create Project");
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    ui.button(pos, true);
    ui.input(egui::RawInput {
        dropped_files: vec![egui::DroppedFile {
            path: Some(second.clone()),
            ..Default::default()
        }],
        ..Default::default()
    });
    ui.button(pos, false);
    assert!(
        !first.exists() && !second.exists(),
        "按下后替换的目录收到了创建命令"
    );
    text(&ui.frame(vec![]), "后来");
    click(&mut ui, "Create Project");
    assert!(second.join("project.xgc").is_file() && !first.exists());
}
