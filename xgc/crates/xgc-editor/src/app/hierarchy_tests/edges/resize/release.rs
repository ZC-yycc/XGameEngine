//! 主键松开和下一次移动有可能在同一帧到达。验证窗口、草稿和工程里的真实修改目标。
use super::super::super::gpu::pointer;
use super::{click, egui, pos2, press, text, vec2, EditorState, Event, HierarchyUi, Pos2};

fn drop_then_move(ui: &mut HierarchyUi<'_>, from: Pos2, at: Pos2, hover: Pos2) {
    press(ui, from, at);
    assert!(egui::DragAndDrop::has_any_payload(&ui.ctx));
    ui.frame(vec![pointer(at, false), Event::PointerMoved(hover)]);
    assert!(!egui::DragAndDrop::has_any_payload(&ui.ctx));
    ui.frame(vec![]);
    assert_eq!(ui.ctx.pointer_hover_pos(), Some(hover));
}

#[test]
fn resize_guard_release_view_above_before_join() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    for label in ["Window", "Game"] {
        click(&mut ui, label);
    }
    let start = text(&ui.frame(vec![]), "Game");
    drop_then_move(&mut ui, start, pos2(610., 92.), pos2(610., 383.));
    let screen = ui.frame(vec![]);
    let scene = text(&screen, "Scene");
    let game = text(&screen, "Game");
    assert!(
        game.y + 140. < scene.y,
        "上方松手后误合并 {game:?} {scene:?}"
    );
    assert!(!ui.app.immersive && !ui.app.state.is_dirty());
}

#[test]
fn resize_guard_release_home_before_crossing_left() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let start = text(&ui.frame(vec![]), "Hierarchy");
    drop_then_move(&mut ui, start, pos2(1260., 350.), pos2(18., 350.));
    let title = text(&ui.frame(vec![]), "Hierarchy");
    assert!(title.x > 650., "右侧松手却放到了左侧 {title:?}");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn resize_guard_release_draft_on_tab_before_crossing_right() {
    let tmp = super::super::static_project();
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
    let tmp = super::super::static_project();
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
fn resize_guard_release_title_lost_focus_before_first_move() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    for label in ["Window", "Game"] {
        click(&mut ui, label);
    }
    let start = text(&ui.frame(vec![]), "Game");
    ui.frame(vec![
        Event::PointerMoved(start),
        pointer(start, true),
        Event::PointerGone,
    ]);
    ui.frame(vec![
        Event::WindowFocused(false),
        Event::WindowFocused(true),
    ]);
    let dest = pos2(610., 92.);
    ui.frame(vec![Event::PointerMoved(dest)]);
    ui.button(dest, false);
    assert_eq!(
        text(&ui.frame(vec![]), "Game"),
        start,
        "失焦又恢复时继续了未开始的拖动"
    );
}

#[test]
fn resize_guard_release_esc_and_hover_after_drop() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    for label in ["Window", "Game"] {
        click(&mut ui, label);
    }
    let start = text(&ui.frame(vec![]), "Game");
    let dest = pos2(610., 92.);
    press(&mut ui, start, dest);
    let mut events = vec![pointer(dest, false), Event::PointerMoved(pos2(580., 380.))];
    events.extend(super::tap(egui::Key::Escape));
    ui.frame(events);
    let hover = pos2(712., 230.);
    let screen = ui.frame(vec![Event::PointerMoved(hover)]);
    assert_eq!(ui.ctx.pointer_hover_pos(), Some(hover));
    assert_eq!(text(&screen, "Game"), start);
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn resize_guard_release_secondary_does_not_reparent() {
    let tmp = super::super::static_project();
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
fn resize_guard_release_after_leaving_title_and_returning() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    for label in ["Window", "Game"] {
        click(&mut ui, label);
    }
    let start = text(&ui.frame(vec![]), "Game");
    let dest = pos2(610., 92.);
    ui.frame(vec![
        Event::PointerMoved(start),
        pointer(start, true),
        Event::PointerGone,
    ]);
    ui.frame(vec![Event::PointerMoved(start + vec2(20., 0.))]);
    ui.frame(vec![Event::PointerMoved(dest)]);
    assert!(
        egui::DragAndDrop::has_any_payload(&ui.ctx),
        "按住主键返回后没有标题拖动"
    );
    ui.frame(vec![pointer(dest, false), Event::PointerGone]);
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Game").y + 140. < text(&screen, "Scene").y);
    assert!(ui.ctx.pointer_hover_pos().is_none());
}

#[test]
fn resize_guard_release_outside_audio_does_not_change_resource() {
    let (_tmp, mut ui) = super::super::super::audio::workspace("Beep.wav");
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
