//! 在真实工程副本里同时派发释放、悬停、失焦和快捷键，核对实际写入和草稿。
use super::{
    audio, egui, focus::tap, gpu::pointer, text, unsaved::click, visible_text, EditorState,
    HierarchyUi,
};
use crate::fixtures::static_project;
use egui::{pos2, vec2, Event, Key, Pos2};

fn press(ui: &mut HierarchyUi<'_>, point: Pos2, end: Pos2) {
    ui.frame(vec![Event::PointerMoved(point)]);
    ui.button(point, true);
    ui.frame(vec![Event::PointerMoved(point + (end - point) * 0.5)]);
    ui.frame(vec![Event::PointerMoved(end)]);
    assert!(
        ui.ctx.dragged_id().is_some(),
        "未抓住分隔线或标题 {point:?}"
    );
}

fn drop_without_focus(ui: &mut HierarchyUi<'_>, end: Pos2, restored: bool) {
    let mut events = vec![Event::WindowFocused(false), pointer(end, false)];
    if restored {
        events.push(Event::WindowFocused(true));
    }
    ui.input(egui::RawInput {
        focused: restored,
        events,
        ..Default::default()
    });
    ui.frame(vec![]);
}

fn drop_then_move(ui: &mut HierarchyUi<'_>, from: Pos2, at: Pos2, hover: Pos2) {
    press(ui, from, at);
    assert!(egui::DragAndDrop::has_any_payload(&ui.ctx));
    ui.frame(vec![pointer(at, false), Event::PointerMoved(hover)]);
    assert!(!egui::DragAndDrop::has_any_payload(&ui.ctx));
    ui.frame(vec![]);
    assert_eq!(ui.ctx.pointer_hover_pos(), Some(hover));
}

#[test]
fn resize_guard_lost_focus_never_reparents_a_branch() {
    for restored in [true, false] {
        let tmp = static_project();
        let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
        ui.frame(vec![]);
        let screen = ui.frame(vec![]);
        let (start, end) = (text(&screen, "#22"), text(&screen, "#14"));
        let before = ui.app.state.world().world_data();
        press(&mut ui, start, end);
        drop_without_focus(&mut ui, end, restored);
        assert!(
            !ui.app.state.can_undo(),
            "失焦后意外提交了改父级，重新聚焦 {restored}"
        );
        assert_eq!(ui.app.state.world().world_data(), before);
        assert!(!ui.app.state.is_dirty());
        press(&mut ui, start, end);
        ui.button(end, false);
        assert!(ui.app.state.undo().unwrap());
        assert_eq!(ui.app.state.world().world_data(), before);
    }
}

#[test]
fn resize_guard_lost_focus_keeps_audio_binding() {
    let (_tmp, mut ui) = audio::workspace("Beep.wav");
    ui.app.content_open = Some(true);
    ui.app.asset_query = "click.wav".into();
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    let (start, end) = (text(&screen, "Click.wav"), text(&screen, "Beep.wav"));
    let before = ui.app.state.world().world_data();
    press(&mut ui, start, end);
    drop_without_focus(&mut ui, end, false);
    assert!(!ui.app.state.can_undo(), "失焦后误换音源");
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.is_dirty());
    press(&mut ui, start, end);
    ui.button(end, false);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn resize_guard_focus_loss_on_release_does_not_drop_on_another_tab() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    for label in ["Preferences", "Scenes", "New scene name (optional)"] {
        click(&mut ui, label);
    }
    ui.frame(vec![Event::Paste("原位".into())]);
    click(&mut ui, "Dock Right");
    let screen = ui.frame(vec![]);
    let start = text(&screen, "Scene List");
    let end = text(&screen, "Editor Preferences") - vec2(13., 0.);
    press(&mut ui, start, end);
    assert!(egui::DragAndDrop::has_any_payload(&ui.ctx));
    drop_without_focus(&mut ui, end, false);
    let screen = ui.frame(vec![]);
    assert_eq!(
        text(&screen, "Scene List"),
        start,
        "失焦松手不能改动停靠位置"
    );
    text(&screen, "原位");
    text(&screen, "Language");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn resize_guard_keeps_save_out_of_press_drag_and_release() {
    use std::fs;
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let file = tmp.0.join("showcase.json");
    let before = fs::read(&file).unwrap();
    ui.app.state.spawn_entity("未提交").unwrap();
    let key = |event: Event| {
        let mut events = vec![event];
        events.extend(tap(Key::S));
        egui::RawInput {
            modifiers: egui::Modifiers::COMMAND,
            events,
            ..Default::default()
        }
    };
    click(&mut ui, "Preferences");
    let start = text(&ui.frame(vec![]), "Editor Preferences");
    ui.frame(vec![Event::PointerMoved(start)]);
    let end = pos2(1262., 295.);
    for event in [
        pointer(start, true),
        Event::PointerMoved(start + vec2(11., 11.)),
        Event::PointerMoved(end),
        pointer(end, false),
    ] {
        ui.input(key(event));
        assert!(ui.app.state.is_dirty(), "调整布局时触发了保存");
        assert_eq!(fs::read(&file).unwrap(), before);
    }
    ui.frame(vec![]);
    ui.input(key(Event::PointerMoved(end)));
    assert!(!ui.app.state.is_dirty());
    assert_ne!(fs::read(&file).unwrap(), before);
}

#[test]
fn resize_guard_release_draft_on_tab_before_crossing_right() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    for label in ["Preferences", "Scenes", "New scene name (optional)"] {
        click(&mut ui, label);
    }
    ui.frame(vec![Event::Paste("海边".into())]);
    click(&mut ui, "Dock Right");
    let screen = ui.frame(vec![]);
    let start = text(&screen, "Scene List");
    let tab = text(&screen, "Editor Preferences") - vec2(13., 0.);
    drop_then_move(&mut ui, start, tab, pos2(1410., 350.));
    let screen = ui.frame(vec![]);
    assert!(
        text(&screen, "Scene List").x < text(&screen, "Editor Preferences").x,
        "草稿未插入指定页签前"
    );
    text(&screen, "海边");
    click(&mut ui, "Cancel");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn resize_guard_release_outside_tree_then_cross_parent() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    let start = text(&screen, "#22");
    let dest = text(&screen, "#14");
    let away = pos2(525., 298.);
    let before = ui.app.state.world().world_data();
    drop_then_move(&mut ui, start, away, dest);
    assert!(!ui.app.state.can_undo(), "松手后才经过父级却重挂对象");
    drop_then_move(&mut ui, start, dest, away);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn resize_guard_release_secondary_does_not_reparent() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    let start = text(&screen, "#22");
    let dest = text(&screen, "#14");
    let before = ui.app.state.world().world_data();
    press(&mut ui, start, dest);
    for pressed in [true, false] {
        ui.frame(vec![Event::PointerButton {
            pos: dest,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    assert!(!ui.app.state.can_undo(), "主键仍按住，释放副键却重挂了对象");
    ui.button(pos2(590., 236.), false);
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn resize_guard_release_outside_audio_does_not_change_resource() {
    let (_tmp, mut ui) = audio::workspace("Beep.wav");
    ui.app.content_open = Some(true);
    ui.app.asset_query = "click.wav".into();
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    let start = text(&screen, "Click.wav");
    let dest = text(&screen, "Beep.wav");
    let away = pos2(557., 53.);
    let before = ui.app.state.world().world_data();
    drop_then_move(&mut ui, start, away, dest);
    assert!(!ui.app.state.can_undo(), "松手后才经过音源却更换了文件");
    drop_then_move(&mut ui, start, dest, away);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn window_menu_keeps_keyboard_away_from_selected_scene_object() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let id = ui.app.state.entities()[1].id;
    ui.app.state.select(Some(id));
    let mode = ui.app.gizmo_mode;
    let before = ui.app.state.world().world_data();
    for (menu, entry) in [("Window", "Arrange Panels"), ("View", "Shading")] {
        click(&mut ui, menu);
        text(&ui.frame(vec![]), entry);
        ui.frame(tap(Key::Delete));
        assert_eq!(
            ui.app.state.world().world_data(),
            before,
            "{menu} 弹出时误删场景实体"
        );
        assert_eq!(
            ui.app.state.selected(),
            Some(id),
            "{menu} 弹出时误删场景实体"
        );
        ui.frame(tap(Key::E));
        assert_eq!(ui.app.gizmo_mode, mode);
        ui.frame(tap(Key::Escape));
        assert!(visible_text(&ui.frame(vec![]), entry).is_none());
        assert_eq!(ui.app.state.selected(), Some(id), "{menu} 收起时误清选择");
        assert!(!ui.app.state.is_dirty());
    }
    ui.frame(tap(Key::E));
    assert_ne!(ui.app.gizmo_mode, mode);
}

#[test]
fn title_escape_and_keys_do_not_change_the_selection_or_the_scene() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let id = ui.app.state.entities()[1].id;
    ui.app.state.select(Some(id));
    let mode = ui.app.gizmo_mode;
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Preferences");
    let start = text(&ui.frame(vec![]), "Editor Preferences");
    let end = pos2(590., 269.);
    press(&mut ui, start, end);
    ui.frame(tap(Key::E));
    assert_eq!(ui.app.gizmo_mode, mode);
    ui.frame(tap(Key::Delete));
    ui.frame(tap(Key::Escape));
    ui.button(end, false);
    assert_eq!(ui.app.state.selected(), Some(id));
    assert_eq!(ui.app.state.world().world_data(), before);
    assert_eq!(text(&ui.frame(vec![]), "Editor Preferences"), start);
    ui.frame(tap(Key::E));
    assert_ne!(ui.app.gizmo_mode, mode);
}

#[test]
fn workspace_focus_lost_and_restored_cannot_delete_or_consume_the_next_key() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let id = ui.app.state.entities()[1].id;
    ui.app.state.select(Some(id));
    let before = ui.app.state.world().world_data();
    ui.frame(vec![]);
    let mut events = vec![Event::WindowFocused(false), Event::WindowFocused(true)];
    events.extend(tap(Key::Delete));
    ui.frame(events);
    assert_eq!(ui.app.state.selected(), Some(id));
    assert_eq!(ui.app.state.world().world_data(), before);
    let mode = ui.app.gizmo_mode;
    ui.frame(tap(Key::E));
    assert_ne!(ui.app.gizmo_mode, mode);
}
