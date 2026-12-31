//! 从场景页签和窗口关闭事件进入，检查每个选择对磁盘、草稿和历史的实际影响。
use super::{egui, key, text, visible_text, EditorState, EntityId, HierarchyUi};
use crate::{fixtures::static_project, scratch::Scratch};
use std::fs;

fn draft() -> (Scratch, HierarchyUi<'static>) {
    let project = static_project();
    let mut editor = EditorState::open(&project.0).unwrap();
    let id = EntityId::from_raw(22);
    editor.select(Some(id));
    editor.checkpoint();
    editor.set_entity_position(id, [-7., 0.5, 0.]).unwrap();
    let mut ui = HierarchyUi::with_state(editor, 1280);
    ui.frame(vec![]);
    (project, ui)
}

pub(super) fn click(ui: &mut HierarchyUi<'_>, label: &str) -> egui::FullOutput {
    ui.frame(vec![]);
    let pos = text(&ui.frame(vec![]), label);
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    ui.click(pos)
}

pub(super) fn request_close(ui: &mut HierarchyUi<'_>) -> egui::FullOutput {
    let mut input = egui::RawInput::default();
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    ui.input(input)
}

fn command(output: &egui::FullOutput, command: egui::ViewportCommand) -> bool {
    output.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&command)
}

#[test]
fn cancel_and_failed_discard_keep_the_original_draft_then_retry_switch() {
    let (project, mut ui) = draft();
    let scene = project.0.join("showcase.json");
    let next = project.0.join("empty.json");
    let bytes = fs::read(&scene).unwrap();
    let original = fs::read(&next).unwrap();
    let world = ui.app.state.world().world_data();
    click(&mut ui, "empty");
    text(&ui.frame(vec![]), "Unsaved Changes");
    ui.frame(vec![key(egui::Key::Delete)]);
    click(&mut ui, "Cancel");
    assert_eq!(ui.app.state.world().world_data(), world);
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(22)));
    assert_eq!(fs::read(&scene).unwrap(), bytes);
    click(&mut ui, "empty");
    fs::write(&next, b"broken").unwrap();
    click(&mut ui, "Save and Open");
    assert_eq!(fs::read(&scene).unwrap(), bytes, "目标损坏时不提前保存");
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    click(&mut ui, "Discard and Open");
    assert_eq!(ui.app.state.current_scene(), Some("showcase.json"));
    assert_eq!(ui.app.state.world().world_data(), world);
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    fs::write(next, original).unwrap();
    click(&mut ui, "Discard and Open");
    assert_eq!(ui.app.state.current_scene(), Some("empty.json"));
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    assert_eq!(fs::read(scene).unwrap(), bytes);
}

#[test]
fn conflicting_save_blocks_switch_and_recovery_saves_only_the_right_copy() {
    let (project, mut ui) = draft();
    let other = static_project();
    let scene = project.0.join("showcase.json");
    let other_scene = other.0.join("showcase.json");
    let other_before = fs::read(&other_scene).unwrap();
    let original = fs::read(&scene).unwrap();
    let world = ui.app.state.world().world_data();
    click(&mut ui, "empty");
    let mut external = original.clone();
    external.push(b' ');
    fs::write(&scene, &external).unwrap();
    click(&mut ui, "Save and Open");
    assert_eq!(ui.app.state.world().world_data(), world);
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(fs::read(&scene).unwrap(), external);
    fs::write(&scene, original).unwrap();
    click(&mut ui, "Save and Open");
    assert_eq!(ui.app.state.current_scene(), Some("empty.json"));
    assert_eq!(xgc_store::load_world(&scene).unwrap(), world);
    assert_eq!(fs::read(&other_scene).unwrap(), other_before);
}

#[test]
fn undoing_to_disk_allows_switch_without_a_prompt() {
    let (_project, mut ui) = draft();
    assert!(ui.app.state.undo().unwrap());
    click(&mut ui, "empty");
    assert_eq!(ui.app.state.current_scene(), Some("empty.json"));
    assert!(visible_text(&ui.frame(vec![]), "Unsaved Changes").is_none());
}

#[test]
fn close_requires_a_choice_and_esc_keeps_the_selection() {
    for save in [true, false] {
        let (project, mut ui) = draft();
        let scene = project.0.join("showcase.json");
        let bytes = fs::read(&scene).unwrap();
        let world = ui.app.state.world().world_data();
        assert!(command(
            &request_close(&mut ui),
            egui::ViewportCommand::CancelClose
        ));
        ui.frame(vec![]);
        let cancelled = ui.frame(vec![key(egui::Key::Escape)]);
        assert!(!command(&cancelled, egui::ViewportCommand::Close));
        assert!(visible_text(&ui.frame(vec![]), "Unsaved Changes").is_none());
        assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(22)));
        assert_eq!(fs::read(&scene).unwrap(), bytes);
        assert!(command(
            &request_close(&mut ui),
            egui::ViewportCommand::CancelClose
        ));
        let output = click(
            &mut ui,
            if save {
                "Save and Close"
            } else {
                "Discard and Close"
            },
        );
        assert!(command(&output, egui::ViewportCommand::Close));
        assert!(!command(
            &request_close(&mut ui),
            egui::ViewportCommand::CancelClose
        ));
        if save {
            assert_eq!(xgc_store::load_world(&scene).unwrap(), world);
        } else {
            assert_eq!(fs::read(&scene).unwrap(), bytes);
        }
    }
}

#[test]
fn first_save_requires_a_new_file_then_regular_save_uses_that_path() {
    let scratch = Scratch::new();
    let existing = scratch.0.join("已有.json");
    let new = scratch.0.join("新建场景.json");
    fs::write(&existing, b"keep").unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    ui.app.state.spawn_entity("未命名场景").unwrap();
    let enter = |ui: &mut HierarchyUi<'_>, path: &std::path::Path| {
        click(ui, "Save");
        click(ui, r"D:\MyGame\scene.json");
        ui.frame(vec![egui::Event::Paste(path.display().to_string())]);
        click(ui, "Save File");
    };
    enter(&mut ui, &existing);
    assert!(ui.app.state.is_dirty() && ui.app.state.path().is_none());
    assert_eq!(fs::read(&existing).unwrap(), b"keep");
    click(&mut ui, "Cancel");
    enter(&mut ui, &new);
    assert_eq!(ui.app.state.path(), Some(new.as_path()));
    assert!(!ui.app.state.is_dirty());
    ui.app.state.spawn_entity("继续编辑").unwrap();
    click(&mut ui, "Save");
    assert_eq!(
        xgc_store::load_world(&new).unwrap(),
        ui.app.state.world().world_data()
    );
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2);
}

#[test]
fn close_conflict_keeps_draft_and_repeated_window_close_never_discards_it() {
    let (project, mut ui) = draft();
    let scene = project.0.join("showcase.json");
    let draft = ui.app.state.world().world_data();
    fs::write(&scene, b"external").unwrap();
    for _ in 0..2 {
        assert!(command(
            &request_close(&mut ui),
            egui::ViewportCommand::CancelClose
        ));
    }
    let output = click(&mut ui, "Save and Close");
    assert!(!command(&output, egui::ViewportCommand::Close));
    click(&mut ui, "Cancel");
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), draft);
    assert_eq!(fs::read(scene).unwrap(), b"external");
}

#[test]
fn closing_during_play_saves_the_edit_world_only_after_confirmation() {
    let (project, mut ui) = draft();
    let scene = project.0.join("showcase.json");
    let bytes = fs::read(&scene).unwrap();
    let draft = ui.app.state.world().world_data();
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    ui.app.state.step().unwrap();
    assert_ne!(ui.app.state.world().world_data(), draft);
    request_close(&mut ui);
    click(&mut ui, "Cancel");
    assert!(ui.app.state.is_playing() && ui.app.state.is_paused());
    assert_eq!(fs::read(&scene).unwrap(), bytes);
    request_close(&mut ui);
    assert!(command(
        &click(&mut ui, "Save and Close"),
        egui::ViewportCommand::Close
    ));
    assert!(!ui.app.state.is_playing());
    assert_eq!(xgc_store::load_world(&scene).unwrap(), draft);
}

#[test]
#[ignore = "只读打开 XGC_SAVE_PROJECT 指定的 XGame 项目，需要 wgpu，串行执行"]
fn unsaved_scene_prompt_at_three_widths() {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::env::var_os("XGC_WINDOWS_OUTPUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("xgc-save"));
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let state = EditorState::load(&root, false).unwrap();
        let mut app = super::EditorApp::new(state, Default::default());
        let id = EntityId::from_raw(25);
        app.state.select(Some(id));
        app.state.set_entity_position(id, [0., 0., 1.5]).unwrap();
        let mut frame = super::gpu::frames_at(width, height, std::time::Instant::now);
        frame(&mut app, vec![], None);
        app.request_scene("scenes/character.json".into());
        frame(&mut app, vec![], None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("save-{width}.png"))),
        );
        for label in [
            "Unsaved Changes",
            "Changed  1",
            "Source project",
            "scenes/showcase.json",
            "scenes/character.json",
            "Save and Open",
            "Discard and Open",
            "Cancel",
        ] {
            text(&screen, label);
        }
        assert!(app.state.is_dirty() && app.state.can_undo());
        assert_eq!(app.state.current_scene(), Some("scenes/showcase.json"));
    }
}

#[test]
fn leave_review_identifies_the_project_and_changed_entities_without_derived_children() {
    let (project, mut ui) = draft();
    request_close(&mut ui);
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    text(&screen, "Changed  1");
    text(&screen, "Added  0");
    text(&screen, "Removed  0");
    text(&screen, "showcase.json");
    text(&screen, "首帧");
    text(&screen, "Standalone");
    text(
        &screen,
        &super::expected_project_path(&project.0)
            .display()
            .to_string(),
    );
    ui.frame(vec![key(egui::Key::Escape)]);
    assert!(ui.app.state.can_undo() && ui.app.state.is_dirty());
}

#[test]
fn leave_review_can_recover_into_a_verified_project_after_external_scene_edits() {
    let (project, mut ui) = draft();
    let tmp = Scratch::new();
    let dest = tmp.0.join("Recovered");
    let scene = project.0.join("showcase.json");
    let world = ui.app.state.world().world_data();
    let mut disk = fs::read(&scene).unwrap();
    disk.push(b' ');
    fs::write(&scene, &disk).unwrap();
    assert!(ui.app.state.save_project_as(&dest).is_err());
    request_close(&mut ui);
    click(&mut ui, "Save and Close");
    let screen = click(&mut ui, "Save a Copy");
    assert!(!command(&screen, egui::ViewportCommand::Close));
    assert!(ui.app.prompt.is_none());
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Paste(dest.display().to_string())]);
    click(&mut ui, "Review Copy");
    click(&mut ui, "Save and Switch");
    assert!(!dest.exists(), "未经确认不可切到与磁盘不同的草稿");
    click(&mut ui, "Use my draft in the copy");
    *disk.last_mut().unwrap() = b'\n';
    fs::write(&scene, &disk).unwrap();
    click(&mut ui, "Save and Switch");
    assert!(!dest.exists() && ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), world);
    click(&mut ui, "Review Copy");
    click(&mut ui, "Use my draft in the copy");
    click(&mut ui, "Save and Switch");
    assert_eq!(fs::read(scene).unwrap(), disk);
    assert_eq!(
        xgc_store::load_world(&dest.join("showcase.json")).unwrap(),
        world
    );
    assert_eq!(
        ui.app.state.project_root().unwrap().canonicalize().unwrap(),
        dest.canonicalize().unwrap()
    );
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn leave_review_can_save_a_standalone_copy_without_overwriting_an_existing_file() {
    let fixture = Scratch::new();
    let scene = fixture.0.join("solo.json");
    let dest = fixture.0.join("Recovered.json");
    let mut state = EditorState::demo();
    state.save_as(&scene).unwrap();
    state.spawn_entity("新草稿").unwrap();
    let world = state.world().world_data();
    let mut ui = HierarchyUi::with_state(state, 1280);
    fs::write(&scene, "external").unwrap();
    click(&mut ui, "Save");
    text(&ui.frame(vec![]), "Save a Copy");
    click(&mut ui, "Save a Copy");
    assert!(ui.app.prompt.is_none());
    let field = r"D:\MyGame\scene.json";
    click(&mut ui, field);
    ui.frame(vec![egui::Event::Paste(dest.display().to_string())]);
    fs::write(&dest, "existing").unwrap();
    click(&mut ui, "Save File");
    assert_eq!(fs::read(&dest).unwrap(), b"existing");
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    click(&mut ui, "Close");
    click(&mut ui, "Window");
    click(&mut ui, "Save Scene As");
    text(&ui.frame(vec![]), dest.to_str().unwrap());
    fs::remove_file(&dest).unwrap();
    click(&mut ui, "Save File");
    assert_eq!(fs::read(&scene).unwrap(), b"external");
    assert_eq!(xgc_store::load_world(&dest).unwrap(), world);
    assert_eq!(ui.app.state.path(), Some(dest.as_path()));
    assert!(!ui.app.state.is_dirty() && ui.app.state.can_undo());
}

#[test]
fn leave_review_shortcut_retains_the_current_scene_and_history() {
    use egui::Modifiers;
    let (_project, mut ui) = draft();
    let before = ui.app.state.world().world_data();
    let mut event = key(egui::Key::S);
    if let egui::Event::Key { modifiers, .. } = &mut event {
        *modifiers = Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..Default::default()
        };
    }
    ui.input(egui::RawInput {
        modifiers: Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..Default::default()
        },
        events: vec![event],
        ..Default::default()
    });
    text(&ui.frame(vec![]), "Review Copy");
    assert!(ui.app.prompt.is_none() && ui.app.state.is_dirty());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn leave_review_summarizes_edits_and_ignores_play_steps() {
    let (_project, mut ui) = draft();
    ui.app.state.select(Some(EntityId::from_raw(24)));
    ui.app.state.delete_selected().unwrap();
    ui.app.state.spawn_entity("草稿").unwrap();
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    ui.app.state.step().unwrap();
    request_close(&mut ui);
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    for label in ["Added  1", "Removed  1", "Changed  1"] {
        text(&screen, label);
    }
    ui.frame(vec![key(egui::Key::Escape)]);
    assert!(ui.app.state.is_dirty() && ui.app.state.is_paused());
}

#[test]
#[ignore = "需要 GPU 和 XGC_WINDOWS_OUTPUT，使用临时副本核对冲突恢复"]
fn leave_review_recovery_windows_at_three_widths() {
    use super::gpu::{frames_at, press};
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let project = static_project();
        let tmp = Scratch::new();
        let dest = tmp.0.join("Recovered");
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app =
            super::EditorApp::new(EditorState::open(&project.0).unwrap(), Default::default());
        let scene = project.0.join("showcase.json");
        app.state.spawn_entity("草稿").unwrap();
        fs::write(&scene, b"outside").unwrap();
        press(width, &mut frame, &mut app, "Save", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Save a Copy",
            Some(&out.join(format!("conflict-{width}.png"))),
        );
        frame(&mut app, vec![], None);
        frame(
            &mut app,
            vec![egui::Event::Text(dest.display().to_string())],
            None,
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Review Copy",
            Some(&out.join(format!("destination-{width}.png"))),
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Use my draft in the copy",
            Some(&out.join(format!("recover-{width}.png"))),
        );
        press(width, &mut frame, &mut app, "Dock Right", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Cancel",
            Some(&out.join(format!("recover-side-{width}.png"))),
        );
        assert_eq!(fs::read(scene).unwrap(), b"outside");
        assert!(!dest.exists() && app.state.is_dirty());
        let mut standalone = super::EditorApp::new(EditorState::demo(), Default::default());
        let mut frame = frames_at(width, height, std::time::Instant::now);
        press(width, &mut frame, &mut standalone, "Save", None);
        press(width, &mut frame, &mut standalone, "Dock Right", None);
        press(
            width,
            &mut frame,
            &mut standalone,
            "Cancel",
            Some(&out.join(format!("single-{width}.png"))),
        );
        assert!(standalone.state.path().is_none());
    }
}

#[test]
fn first_save_close_requires_a_created_file_and_closing_the_tab_forgets_the_exit() {
    for reopen in [false, true] {
        let dir = Scratch::new();
        let path = dir.0.join("新场景.json");
        let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
        ui.app.state.spawn_entity("草稿").unwrap();
        let world = ui.app.state.world().world_data();
        assert!(command(
            &request_close(&mut ui),
            egui::ViewportCommand::CancelClose
        ));
        assert!(!command(
            &click(&mut ui, "Save and Close"),
            egui::ViewportCommand::Close
        ));
        assert!(ui.app.prompt.is_none() && ui.app.state.is_dirty());
        click(&mut ui, r"D:\MyGame\scene.json");
        ui.frame(vec![egui::Event::Paste(path.display().to_string())]);
        if reopen {
            click(&mut ui, "Close");
            click(&mut ui, "Window");
            click(&mut ui, "Save Scene As");
            text(&ui.frame(vec![]), path.to_str().unwrap());
        }
        assert!(!path.exists());
        let output = click(
            &mut ui,
            if reopen {
                "Save File"
            } else {
                "Save and Close"
            },
        );
        assert_eq!(command(&output, egui::ViewportCommand::Close), !reopen);
        assert_eq!(xgc_store::load_world(&path).unwrap(), world);
        assert!(!ui.app.state.is_dirty());
    }
}

#[test]
fn first_save_revalidates_project_destination_before_writing_a_standalone_draft() {
    let dir = Scratch::new();
    let project = dir.0.join("目标");
    let path = dir.0.join("场景.json");
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    ui.app.state.spawn_entity("离开前的草稿").unwrap();
    let world = ui.app.state.world().world_data();
    click(&mut ui, "Project");
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Paste(project.display().to_string())]);
    click(&mut ui, "Create Project");
    click(&mut ui, "Save and Open");
    assert!(ui.app.prompt.is_none() && !project.exists());
    click(&mut ui, r"D:\MyGame\scene.json");
    ui.frame(vec![egui::Event::Paste(path.display().to_string())]);
    fs::create_dir(&project).unwrap();
    let other = project.join("occupied");
    fs::write(&other, b"other").unwrap();
    click(&mut ui, "Save and Open");
    assert!(!path.exists() && ui.app.state.is_dirty());
    assert_eq!(ui.app.state.world().world_data(), world);
    assert_eq!(fs::read(&other).unwrap(), b"other");
    fs::remove_file(other).unwrap();
    click(&mut ui, "Save and Open");
    assert_eq!(xgc_store::load_world(&path).unwrap(), world);
    assert_eq!(ui.app.state.project_name(), Some("目标"));
}

#[test]
fn leave_review_escape_does_not_clear_selected_entity_or_path_in_a_project_copy() {
    let (_project, mut ui) = draft();
    let tmp = Scratch::new();
    let path = tmp.0.join("副本");
    let before = ui.app.state.selected().unwrap();
    click(&mut ui, "Save As");
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Paste(path.display().to_string())]);
    click(&mut ui, "Review Copy");
    ui.frame(vec![key(egui::Key::Escape)]);
    assert_eq!(ui.app.state.selected(), Some(before));
    assert!(visible_text(&ui.frame(vec![]), "Save Project As").is_none());
    click(&mut ui, "Save As");
    text(&ui.frame(vec![]), path.to_str().unwrap());
    assert!(!path.exists() && ui.app.state.is_dirty());
}

#[test]
fn leave_review_escape_in_the_save_file_page_cancels_exit_and_keeps_the_scene_selection() {
    let dir = Scratch::new();
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let id = ui.app.state.spawn_entity("选中项").unwrap();
    let path = dir.0.join("已有.json");
    fs::write(&path, b"other").unwrap();
    request_close(&mut ui);
    click(&mut ui, "Save and Close");
    click(&mut ui, r"D:\MyGame\scene.json");
    ui.frame(vec![egui::Event::Paste(path.display().to_string())]);
    click(&mut ui, "Save and Close");
    ui.frame(vec![key(egui::Key::Escape)]);
    assert_eq!(ui.app.state.selected(), Some(id));
    assert!(visible_text(&ui.frame(vec![]), "Save Scene As").is_none());
    click(&mut ui, "Save");
    let screen = ui.frame(vec![]);
    text(&screen, path.to_str().unwrap());
    text(&screen, "Save File");
    assert_eq!(fs::read(&path).unwrap(), b"other");
}

#[test]
fn draft_guard_reloading_the_saved_scene_does_not_restore_the_previous_bytes() {
    let (source, mut ui) = draft();
    let world = ui.app.state.world().world_data();
    ui.app.request_scene("showcase.json".into());
    click(&mut ui, "Save and Open");
    assert_eq!(
        xgc_store::load_world(&source.0.join("showcase.json")).unwrap(),
        world
    );
    assert!(
        ui.app.state.world().world_data() == world,
        "重开时用保存前的世界覆盖了草稿"
    );
    assert!(!ui.app.state.is_dirty());
    ui.app.state.save().unwrap();
}

#[test]
fn draft_guard_discard_does_not_consume_edits_made_after_review() {
    let (_source, mut ui) = draft();
    click(&mut ui, "empty");
    text(&ui.frame(vec![]), "Unsaved Changes");
    let id = ui.app.state.spawn_entity("未复核的新改动").unwrap();
    click(&mut ui, "Discard and Open");
    assert!(
        ui.app.state.world().key(id).is_some(),
        "旧确认丢弃了未复核的编辑"
    );
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
}

#[test]
fn draft_guard_pressed_discard_cannot_turn_into_exit() {
    let (_source, mut ui) = draft();
    click(&mut ui, "empty");
    ui.frame(vec![]);
    let button = text(&ui.frame(vec![]), "Discard and Open");
    ui.frame(vec![egui::Event::PointerMoved(button)]);
    ui.button(button, true);
    assert!(command(
        &request_close(&mut ui),
        egui::ViewportCommand::CancelClose
    ));
    let released = ui.button(button, false);
    assert!(
        !command(&released, egui::ViewportCommand::Close),
        "松键把切场变成了退出"
    );
    assert!(!ui.app.close_confirmed && ui.app.state.is_dirty());
    text(&ui.frame(vec![]), "Discard and Close");
}

#[test]
fn draft_guard_previous_confirmation_cannot_save_a_reopened_scene() {
    let (source, mut ui) = draft();
    request_close(&mut ui);
    ui.frame(vec![]);
    let path = source.0.join("showcase.json");
    let bytes = fs::read(&path).unwrap();
    let mut next = EditorState::open(&source.0).unwrap();
    next.spawn_entity("下一次的草稿").unwrap();
    ui.app.state = next;
    click(&mut ui, "Save and Close");
    assert!(
        fs::read(path).unwrap() == bytes,
        "旧确认写入了重新打开的场景"
    );
    assert!(ui.app.state.is_dirty() && !ui.app.close_confirmed);
}

#[test]
fn draft_guard_first_save_cannot_write_another_document() {
    let tmp = Scratch::new();
    let file = tmp.0.join("first.json");
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    ui.app.state.spawn_entity("原草稿").unwrap();
    request_close(&mut ui);
    click(&mut ui, "Save and Close");
    click(&mut ui, r"D:\MyGame\scene.json");
    ui.frame(vec![egui::Event::Paste(file.display().to_string())]);
    let mut next = EditorState::demo();
    next.spawn_entity("另一草稿").unwrap();
    ui.app.state = next;
    click(&mut ui, "Save and Close");
    assert!(!file.exists(), "原首次保存表单写出了另一份草稿");
    assert!(ui.app.state.is_dirty() && !ui.app.close_confirmed);
}
