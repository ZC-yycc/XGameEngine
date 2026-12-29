//! 从场景页签和窗口关闭事件进入，检查每个选择对磁盘、草稿和历史的实际影响。
use super::{egui, key, text, visible_text, EditorState, EntityId, HierarchyUi};
use crate::{app::first_frame_tests::static_project, scratch::Scratch};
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
    let out = std::env::temp_dir().join("xgc-save");
    for width in [1280, 1440, 1920] {
        let state = EditorState::load(&root, false).unwrap();
        let mut app = super::EditorApp::new(state, Default::default());
        let id = EntityId::from_raw(25);
        app.state.select(Some(id));
        app.state.set_entity_position(id, [0., 0., 1.5]).unwrap();
        let mut frame = super::gpu::frames(width);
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
