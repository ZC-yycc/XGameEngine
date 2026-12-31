//! 用真实键盘、选择和退出请求检查重命名的提交边界。
use super::{
    egui, key, text,
    unsaved::{click, request_close},
    visible_text, EditorState, EntityId, HierarchyUi, Name, World,
};
use crate::{fixtures::static_project, scratch::Scratch};

fn open() -> (Scratch, HierarchyUi<'static>) {
    let tmp = static_project();
    let ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    (tmp, ui)
}
fn tap(ui: &mut HierarchyUi<'_>, code: egui::Key) {
    let mut release = key(code);
    if let egui::Event::Key { pressed, .. } = &mut release {
        *pressed = false;
    }
    ui.frame(vec![key(code), release]);
    ui.frame(vec![]);
}

fn input(ui: &mut HierarchyUi<'_>, next: &str) {
    ui.frame(vec![egui::Event::Text(next.into())]);
    ui.frame(vec![]);
}

fn name(ui: &HierarchyUi<'_>, raw: u64) -> Option<String> {
    let w = ui.app.state.world();
    w.get::<Name>(w.key(EntityId::from_raw(raw))?)
        .map(|name| name.value.clone())
}

#[test]
fn hierarchy_naming_f2_edits_one_of_two_equal_names_and_round_trips() {
    let (tmp, mut ui) = open();
    click(&mut ui, "#13");
    tap(&mut ui, egui::Key::F2);
    text(&ui.frame(vec![]), "Rename #13");
    input(&mut ui, "Pillar");
    tap(&mut ui, egui::Key::Enter);
    assert_eq!(name(&ui, 13), name(&ui, 22));
    let link = |ui: &HierarchyUi<'_>| {
        let w = ui.app.state.world();
        w.get::<xgc_world::PrefabInstance>(w.key(EntityId::from_raw(22)).unwrap())
            .unwrap()
            .clone()
    };
    let original = link(&ui);
    click(&mut ui, "#22");
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "塔・탑");
    click(&mut ui, "#13");
    click(&mut ui, "Apply Name");
    assert_eq!(name(&ui, 13).unwrap(), "Pillar");
    assert_eq!(name(&ui, 22).unwrap(), "塔・탑");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(13)));
    click(&mut ui, "Undo");
    assert_eq!(name(&ui, 13), name(&ui, 22));
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    let mut reopened = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    text(&reopened.frame(vec![]), "塔・탑");
    assert_eq!(name(&reopened, 22).unwrap(), "塔・탑");
    assert!(original.root);
    assert_eq!(link(&reopened), original);
}

#[test]
fn hierarchy_naming_hidden_draft_blocks_exit_play_and_scene_switch_then_cancels_cleanly() {
    let (tmp, mut ui) = open();
    let path = tmp.0.join("showcase.json");
    let bytes = std::fs::read(&path).unwrap();
    click(&mut ui, "#14");
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "Draft name");
    super::projects::panels::arrange(&mut ui, "Hierarchy", "Close");
    text(&ui.frame(vec![]), "Name draft");
    let out = request_close(&mut ui);
    assert!(out.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::CancelClose));
    text(&ui.frame(vec![]), "Draft name");
    click(&mut ui, "Play");
    assert!(!ui.app.state.is_playing());
    click(&mut ui, "empty");
    assert_eq!(ui.app.state.current_scene(), Some("showcase.json"));
    text(&ui.frame(vec![]), "Draft name");
    tap(&mut ui, egui::Key::Escape);
    assert!(visible_text(&ui.frame(vec![]), "Name draft").is_none());
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn hierarchy_naming_root_fold_and_unnamed_entity_have_distinct_hit_regions() {
    let mut world = World::new();
    let key = world.spawn((xgc_world::Transform::default(),));
    let id = world.entity(key).unwrap();
    let label = format!("#{id}");
    let mut ui = HierarchyUi::new(world, 1280);
    click(&mut ui, "Scene  Untitled");
    assert!(visible_text(&ui.frame(vec![]), &label).is_none());
    click(&mut ui, "Scene  Untitled");
    click(&mut ui, &label);
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "   ");
    tap(&mut ui, egui::Key::Enter);
    text(&ui.frame(vec![]), "Enter a non-empty name");
    assert!(name(&ui, id.raw()).is_none());
    input(&mut ui, "First name");
    tap(&mut ui, egui::Key::Enter);
    assert_eq!(name(&ui, id.raw()).as_deref(), Some("First name"));
    assert!(ui.app.state.undo().unwrap());
    assert!(name(&ui, id.raw()).is_none() && !ui.app.state.can_undo());
}

#[test]
fn hierarchy_naming_external_change_rejects_stale_draft_and_allows_retry() {
    use xgc_reflect::{Component, Value};
    let (_tmp, mut ui) = open();
    let id = EntityId::from_raw(13);
    click(&mut ui, "#13");
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "Unsubmitted");
    ui.app
        .state
        .edit_field(
            id,
            Name::ID.0,
            "value",
            Value::String("Inspector change".into()),
        )
        .unwrap();
    click(&mut ui, "Apply Name");
    let out = ui.frame(vec![]);
    text(&out, "Name changed. Cancel and retry.");
    text(&out, "Unsubmitted");
    assert_eq!(name(&ui, 13).as_deref(), Some("Inspector change"));
    click(&mut ui, "Cancel");
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "Retry");
    tap(&mut ui, egui::Key::Enter);
    assert_eq!(name(&ui, 13).as_deref(), Some("Retry"));
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(name(&ui, 13).as_deref(), Some("Inspector change"));
}

#[test]
fn hierarchy_naming_context_targets_the_clicked_row_and_returns_when_filtered() {
    let (_tmp, mut ui) = open();
    click(&mut ui, "#13");
    let before = name(&ui, 13);
    let pos = text(&ui.frame(vec![]), "#22");
    for pressed in [true, false] {
        ui.frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    click(&mut ui, "Rename");
    input(&mut ui, "Keep me");
    let out = ui.frame(vec![]);
    let inline = text(&out, "Keep me");
    assert!(inline.y > text(&out, "#15").y && inline.y < text(&out, "#23").y);
    click(&mut ui, "Search objects");
    input(&mut ui, "#13");
    let out = ui.frame(vec![]);
    text(&out, "Name draft");
    assert!(visible_text(&out, "#23").is_none());
    click(&mut ui, "Name draft");
    text(&ui.frame(vec![]), "Keep me");
    tap(&mut ui, egui::Key::Enter);
    assert_eq!(name(&ui, 13), before);
    assert_eq!(name(&ui, 22).as_deref(), Some("Keep me"));
}

#[test]
fn hierarchy_naming_save_and_project_copy_cannot_bypass_an_unsubmitted_field() {
    let (tmp, mut ui) = open();
    let path = tmp.0.join("showcase.json");
    let original = std::fs::read(&path).unwrap();
    click(&mut ui, "#13");
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "Never written");
    for label in ["Save", "Save As", "Project", "Delete"] {
        click(&mut ui, label);
        assert!(ui.app.prompt.is_none(), "{label}");
        text(&ui.frame(vec![]), "Never written");
        assert!(!ui.app.state.is_dirty());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    #[cfg(windows)]
    {
        click(&mut ui, "Export Game");
        let out = ui.frame(vec![]);
        text(&out, "Apply or cancel the name draft first");
        assert!(!ui.app.windows.exporting());
    }
}

#[test]
fn hierarchy_naming_enter_keeps_final_text_event_in_the_same_frame() {
    let (_tmp, mut ui) = open();
    click(&mut ui, "#13");
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "Object");
    ui.frame(vec![egui::Event::Text(" 42".into()), key(egui::Key::Enter)]);
    ui.frame(vec![]);
    assert_eq!(name(&ui, 13).as_deref(), Some("Object 42"));
    assert!(visible_text(&ui.frame(vec![]), "Name draft").is_none());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只修改内存中的名称"]
fn hierarchy_naming_at_three_widths() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let mut frame = frames_at(width, height, Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        let id = EntityId::from_raw(22);
        frame(&mut app, vec![], None);
        press(width, &mut frame, &mut app, "Scene  showcase.json", None);
        let (folded, _) = frame(&mut app, vec![], Some(&shot("collapsed")));
        assert!(visible_text(&folded, "#13").is_none());
        press(width, &mut frame, &mut app, "Scene  showcase.json", None);
        press(width, &mut frame, &mut app, "#22", None);
        let label = |app: &EditorApp<'_>, id| {
            let w = app.state.world();
            w.get::<Name>(w.key(id).unwrap()).unwrap().value.clone()
        };
        let before = label(&app, id);
        let sibling = label(&app, EntityId::from_raw(21));
        frame(&mut app, vec![key(egui::Key::F2)], None);
        frame(&mut app, vec![], None);
        let next = "塔・탑  Башня";
        frame(&mut app, vec![egui::Event::Text(next.into())], None);
        let (draft, _) = frame(&mut app, vec![], Some(&shot("draft")));
        text(&draft, next);
        assert_eq!(label(&app, id), before);
        press(width, &mut frame, &mut app, "Apply Name", None);
        frame(&mut app, vec![], Some(&shot("named")));
        assert_eq!(label(&app, id), next);
        assert_eq!(label(&app, EntityId::from_raw(21)), sibling);
        press(width, &mut frame, &mut app, "Undo", None);
        frame(&mut app, vec![], Some(&shot("undo")));
        assert_eq!(label(&app, id), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

#[test]
fn hierarchy_naming_undo_cannot_remove_the_new_target_or_leave_an_orphan_draft() {
    let (_tmp, mut ui) = open();
    click(&mut ui, "Entity");
    let target = ui.app.state.selected().unwrap();
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "Keep this object");
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().key(target).is_some());
    text(&ui.frame(vec![]), "Keep this object");
    click(&mut ui, "Apply Name");
    assert_eq!(name(&ui, target.raw()).as_deref(), Some("Keep this object"));
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().key(target).is_some());
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().key(target).is_none());
}

#[test]
fn hierarchy_naming_prefab_apply_cannot_publish_the_name_before_submission() {
    let (tmp, mut ui) = super::apply::pillar();
    let original = name(&ui, 22);
    let prefab = tmp.0.join("Prefabs/Pillar.prefab.json");
    let bytes = std::fs::read(&prefab).unwrap();
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "New name");
    for label in ["Apply", "Revert"] {
        click(&mut ui, label);
        assert!(ui.app.prompt.is_none());
        text(&ui.frame(vec![]), "Apply or cancel the name draft first");
        assert_eq!(name(&ui, 22), original);
        assert!(!ui.app.state.can_undo());
        assert_eq!(std::fs::read(&prefab).unwrap(), bytes);
    }
}

#[test]
fn hierarchy_naming_esc_works_inside_maximize_and_the_bottom_tabs() {
    use super::projects::panels::arrange;
    for location in ["Bottom", "Maximize", "Right"] {
        let (_tmp, mut ui) = open();
        click(&mut ui, "#22");
        arrange(&mut ui, "Hierarchy", location);
        tap(&mut ui, egui::Key::F2);
        input(&mut ui, "Change draft");
        text(&ui.frame(vec![]), "Change draft");
        tap(&mut ui, egui::Key::Escape);
        let out = ui.frame(vec![]);
        assert!(visible_text(&out, "Change draft").is_none());
        assert_eq!(ui.app.windows.maximized(), location == "Maximize");
        assert_eq!(name(&ui, 22).as_deref(), Some("Pillar"));
    }
}

#[test]
fn object_review_cannot_rename_same_id_in_reopened_scene() {
    let (tmp, mut ui) = open();
    click(&mut ui, "#13");
    tap(&mut ui, egui::Key::F2);
    input(&mut ui, "Stale draft");
    let before = name(&ui, 13);
    ui.app.state = EditorState::open(&tmp.0).unwrap();
    click(&mut ui, "Apply Name");
    assert_eq!(name(&ui, 13), before);
    assert!(!ui.app.state.can_undo());
}
