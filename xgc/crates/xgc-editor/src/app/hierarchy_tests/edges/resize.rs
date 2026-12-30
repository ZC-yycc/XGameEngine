//! 调整工作区时键盘不能误改选中对象，取消应回到按下鼠标前的尺寸。
mod release;
use super::super::focus::tap;
use super::{click, egui, text, EditorState, HierarchyUi};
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

fn cancel(ui: &mut HierarchyUi<'_>, point: Pos2, escape: bool) {
    if escape {
        ui.frame(tap(Key::Escape));
    } else {
        ui.input(egui::RawInput {
            focused: false,
            ..Default::default()
        });
    }
    ui.frame(vec![Event::PointerMoved(point + vec2(8., 8.))]);
    ui.button(point, false);
    ui.frame(vec![]);
}

fn drop_without_focus(ui: &mut HierarchyUi<'_>, end: Pos2, restored: bool) {
    let mut events = vec![
        Event::WindowFocused(false),
        super::super::gpu::pointer(end, false),
    ];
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

// 慢帧可能先收到最后一段位移和松手，随后还收到已经松开时的悬停移动。
fn finish(ui: &mut HierarchyUi<'_>, end: Pos2, escape: bool) {
    let mut events = vec![
        Event::PointerMoved(end),
        super::super::gpu::pointer(end, false),
    ];
    events.push(Event::PointerMoved(end + vec2(17., 12.)));
    if escape {
        events.extend(tap(Key::Escape));
    }
    ui.frame(events);
    assert!(ui.ctx.dragged_id().is_none());
    ui.frame(vec![]);
}

#[test]
fn resize_guard_split_uses_release_even_with_later_hover() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    for name in ["Window", "Game"] {
        click(&mut ui, name);
    }
    let game = text(&ui.frame(vec![]), "Game");
    let start = pos2(600., game.y - 21.);
    let mid = start - vec2(0., 22.);
    let end = start - vec2(0., 72.);
    press(&mut ui, start, mid);
    drop_without_focus(&mut ui, end, true);
    assert_eq!(text(&ui.frame(vec![]), "Game"), game);
    press(&mut ui, start, mid);
    finish(&mut ui, end, true);
    assert_eq!(text(&ui.frame(vec![]), "Game"), game);
    press(&mut ui, start, mid);
    finish(&mut ui, end, false);
    let y = text(&ui.frame(vec![]), "Game").y;
    assert!(
        (game.y - y - 72.).abs() < 1.1,
        "实际移动 {} 点，应为 72 点",
        game.y - y
    );
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn resize_guard_split_quick_drag_and_double_click_are_distinct() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    for name in ["Window", "Game"] {
        click(&mut ui, name);
    }
    let game = text(&ui.frame(vec![]), "Game");
    let start = pos2(600., game.y - 21.);
    let end = start - vec2(0., 60.);
    ui.button(start, true);
    finish(&mut ui, end, false);
    let y = text(&ui.frame(vec![]), "Game").y;
    assert!(
        (game.y - y - 60.).abs() < 1.1,
        "快速拖动实际移动 {} 点",
        game.y - y
    );
    let moved = ui.app.game.fraction;
    let point = end + vec2(0., 1.);
    ui.button(point, true);
    ui.button(point, false);
    assert_eq!(ui.app.game.fraction, moved, "单击不应移动分隔线");
    ui.button(point, true);
    ui.button(point, false);
    assert_eq!(ui.app.game.fraction, 0.5, "双击应等分");
    assert_eq!(text(&ui.frame(vec![]), "Game"), game);
}

#[test]
fn resize_guard_panels_use_release_even_with_later_hover() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1920);
    click(&mut ui, "Preferences");
    ui.frame(vec![]);
    for (name, axis, sign) in [
        ("work-bottom", 1, -1.),
        ("xgc-inspector", 0, -1.),
        ("xgc-hierarchy", 0, 1.),
    ] {
        let read = |ui: &HierarchyUi<'_>| {
            egui::containers::panel::PanelState::load(&ui.ctx, egui::Id::new(name))
                .unwrap()
                .rect
        };
        let old = read(&ui);
        let mut edge = old.center();
        edge[axis] += old.size()[axis] * 0.5 * sign;
        let mut mid = edge;
        mid[axis] += sign * 12.;
        let mut end = edge;
        end[axis] += sign * 44.;
        press(&mut ui, edge, mid);
        finish(&mut ui, end, true);
        assert_eq!(read(&ui), old);
        press(&mut ui, edge, mid);
        finish(&mut ui, end, false);
        let diff = read(&ui).size()[axis] - old.size()[axis];
        assert!(
            (diff - 44.).abs() < 1.1,
            "{name} 实际增加 {diff} 点，应为 44 点"
        );
    }
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn resize_guard_lost_focus_never_reparents_a_branch() {
    for restored in [true, false] {
        let tmp = super::static_project();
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
    let (_tmp, mut ui) = super::super::audio::workspace("Beep.wav");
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
    let tmp = super::static_project();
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
    let tmp = super::static_project();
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
    let start = text(&ui.frame(vec![]), "Hierarchy");
    ui.frame(vec![Event::PointerMoved(start)]);
    let end = pos2(1262., 295.);
    for event in [
        super::super::gpu::pointer(start, true),
        Event::PointerMoved(start + vec2(11., 11.)),
        Event::PointerMoved(end),
        super::super::gpu::pointer(end, false),
    ] {
        ui.input(key(event));
        assert!(ui.app.state.is_dirty(), "调整布局时触发了保存");
        assert_eq!(fs::read(&file).unwrap(), before);
    }
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Hierarchy").x > 700.);
    ui.input(key(Event::PointerMoved(end)));
    assert!(!ui.app.state.is_dirty());
    assert_ne!(fs::read(&file).unwrap(), before);
}

#[test]
fn resize_guard_keeps_keys_out_of_panel_title_drag() {
    for label in ["Hierarchy", "Game", "Scene", "Editor Preferences"] {
        let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
        let id = ui.app.state.entities()[1].id;
        ui.app.state.select(Some(id));
        let tool = ui.app.gizmo_mode;
        let before = ui.app.state.world().len();
        for name in ["Window", "Game"] {
            click(&mut ui, name);
        }
        if label == "Editor Preferences" {
            click(&mut ui, "Preferences");
        }
        let start = text(&ui.frame(vec![]), label);
        let end = pos2(642., 653.);
        press(&mut ui, start, end);
        assert!(egui::DragAndDrop::has_any_payload(&ui.ctx));
        ui.frame(tap(Key::Delete));
        assert_eq!(
            ui.app.state.world().len(),
            before,
            "{label} 拖动期间按键误删"
        );
        ui.frame(tap(Key::E));
        assert_eq!(ui.app.gizmo_mode, tool);
        cancel(&mut ui, end, true);
        assert_eq!(text(&ui.frame(vec![]), label), start);
        assert_eq!(ui.app.state.selected(), Some(id));
        assert!(!ui.app.state.is_dirty());
        ui.frame(tap(Key::E));
        assert_ne!(ui.app.gizmo_mode, tool);
    }
}

#[test]
fn resize_guard_right_bottom_and_reversed_split_use_rendered_sizes() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1920);
    click(&mut ui, "Preferences");
    ui.frame(vec![]);
    for (name, axis) in [("work-bottom", 1), ("xgc-inspector", 0)] {
        let read = |ui: &HierarchyUi<'_>| {
            egui::containers::panel::PanelState::load(&ui.ctx, egui::Id::new(name))
                .unwrap()
                .rect
        };
        let old = read(&ui);
        let edge = if axis == 0 {
            old.left_center()
        } else {
            old.center_top()
        };
        let mut dest = edge;
        dest[axis] -= 35.;
        press(&mut ui, edge, dest);
        let screen = ui.frame(vec![]);
        let size = read(&ui).size()[axis];
        assert!(
            (size - old.size()[axis] - 35.).abs() < 1.1,
            "{old:?} {size}"
        );
        let tag = if axis == 0 { "Width" } else { "Height" };
        text(&screen, &format!("{tag} {size:.0} pt    Esc to cancel"));
        cancel(&mut ui, dest, true);
        assert_eq!(read(&ui), old);
    }
    click(&mut ui, "Close");
    for name in ["Window", "Game"] {
        click(&mut ui, name);
    }
    let game = text(&ui.frame(vec![]), "Game");
    super::drag_to(&mut ui, game, pos2(342., 340.), false);
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Game").x < text(&screen, "Scene").x);
    let edge = |name: &str| {
        egui::containers::panel::PanelState::load(&ui.ctx, egui::Id::new(name))
            .unwrap()
            .rect
    };
    let origin = pos2(
        (edge("xgc-hierarchy").right() + edge("xgc-inspector").left()) * 0.5,
        330.,
    );
    let dest = pos2(774., 110.);
    press(&mut ui, origin, dest);
    let screen = ui.frame(vec![]);
    let pct = (ui.app.game.fraction * 100.).round() as u32;
    assert_ne!(pct, 50);
    text(
        &screen,
        &format!("Scene {}%   Game {pct}%    Esc to cancel", 100 - pct),
    );
    cancel(&mut ui, dest, true);
    assert_eq!(ui.app.game.fraction, 0.5);
}

#[test]
fn resize_guard_cancels_a_split_on_escape_and_lost_focus() {
    for escape in [true, false] {
        let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
        let id = ui.app.state.entities()[1].id;
        ui.app.state.select(Some(id));
        for name in ["Window", "Game"] {
            click(&mut ui, name);
        }
        ui.app.game.fraction = 0.43;
        let game = text(&ui.frame(vec![]), "Game");
        let line = pos2(650., game.y - 21.);
        let end = line + vec2(0., 69.);
        press(&mut ui, line, end);
        assert!(ui.app.game.fraction > 0.5);
        cancel(&mut ui, end, escape);
        assert_eq!(ui.app.game.fraction, 0.43, "取消后应恢复原分屏比例");
        assert_eq!(text(&ui.frame(vec![]), "Game"), game);
        assert_eq!(ui.app.state.selected(), Some(id));
        assert!(!ui.app.state.is_dirty());
    }
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn resize_guard_real_scene_at_three_widths() {
    use super::super::{
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dawn = root.parent().unwrap().join("Dawnline");
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| out.join(format!("{tag}-{w}.png"));
        let now = Instant::now();
        let mut frame = frames_at(w, h, || now);
        let mut app = EditorApp::new(EditorState::load(&dawn, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        press(w, &mut frame, &mut app, "Hood", None);
        let selected = app.state.selected().unwrap();
        let (screen, _) = frame(&mut app, vec![], None);
        let title = text(&screen, "Hierarchy");
        let target = pos2(w as f32 - 18., 286.);
        frame(&mut app, vec![Event::PointerMoved(title)], None);
        frame(&mut app, vec![pointer(title, true)], None);
        frame(
            &mut app,
            vec![Event::PointerMoved(title + vec2(30., 30.))],
            None,
        );
        frame(&mut app, vec![Event::PointerMoved(target)], None);
        let armed = frame(&mut app, tap(Key::Delete), Some(&shot("drag-protected"))).0;
        text(&armed, "Dock Right");
        assert_eq!(app.state.selected(), Some(selected));
        assert_eq!(app.state.world().world_data(), before);
        frame(&mut app, tap(Key::Escape), None);
        frame(&mut app, vec![pointer(target, false)], None);
        assert_eq!(text(&frame(&mut app, vec![], None).0, "Hierarchy"), title);
        for label in ["Scenes", "Dock Left", "New scene name (optional)"] {
            press(w, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![Event::Paste("山顶".into())], None);
        let (_, old) = frame(&mut app, vec![], Some(&shot("draft-start")));
        let edge = old.left_center();
        let end = edge - vec2(30., 0.);
        frame(&mut app, vec![Event::PointerMoved(edge)], None);
        frame(&mut app, vec![pointer(edge, true)], None);
        frame(&mut app, vec![Event::PointerMoved(end)], None);
        let (screen, moved) = frame(&mut app, tap(Key::Delete), Some(&shot("panel-resizing")));
        assert_eq!(moved.left(), old.left() - 30.);
        text(
            &screen,
            &format!("Width {:.0} pt    Esc to cancel", moved.left()),
        );
        frame(&mut app, tap(Key::Escape), None);
        frame(&mut app, vec![pointer(end, false)], None);
        let (screen, restored) = frame(&mut app, vec![], Some(&shot("panel-cancel")));
        assert_eq!(restored, old);
        text(&screen, "山顶");
        assert_eq!(app.state.selected(), Some(selected));
        for button in ["Cancel", "Window", "Game", "Play", "Pause", "Step"] {
            press(w, &mut frame, &mut app, button, None);
        }
        let (_, area) = frame(&mut app, vec![], Some(&shot("split-start")));
        let before_split = app.game.fraction;
        let line = area.center_bottom() + vec2(0., 3.);
        let end = line - vec2(0., 62.);
        frame(&mut app, vec![Event::PointerMoved(line)], None);
        frame(&mut app, vec![pointer(line, true)], None);
        frame(&mut app, vec![Event::PointerMoved(end)], None);
        let (screen, changed) = frame(&mut app, vec![], Some(&shot("split-resizing")));
        assert_eq!(changed.bottom(), area.bottom() - 62.);
        let first = (app.game.fraction * 100.).round() as u32;
        text(
            &screen,
            &format!("Scene {first}%   Game {}%    Esc to cancel", 100 - first),
        );
        frame(&mut app, tap(Key::Escape), None);
        frame(&mut app, vec![pointer(end, false)], None);
        let (_, reset) = frame(&mut app, vec![], Some(&shot("split-cancel")));
        assert_eq!(reset, area);
        assert_eq!(app.game.fraction, before_split);
        frame(&mut app, vec![Event::PointerMoved(line)], None);
        frame(&mut app, vec![pointer(line, true)], None);
        frame(
            &mut app,
            vec![Event::PointerMoved(line - vec2(0., 18.))],
            None,
        );
        frame(
            &mut app,
            vec![
                Event::PointerMoved(end),
                pointer(end, false),
                Event::PointerMoved(line),
            ],
            None,
        );
        let (_, released) = frame(&mut app, vec![], Some(&shot("split-released")));
        assert_eq!(released, changed);
        assert_eq!(app.state.play_log.step, 1);
        assert!(!app.game.focused);
        press(w, &mut frame, &mut app, "Stop", None);
        frame(&mut app, vec![], None);
        assert_eq!(app.state.selected(), Some(selected));
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn resize_guard_cancels_panel_size_with_draft_and_selection() {
    let tmp = super::static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let id = ui.app.state.entities()[1].id;
    ui.app.state.select(Some(id));
    for label in ["Scenes", "Dock Left", "New scene name (optional)"] {
        click(&mut ui, label);
    }
    ui.frame(vec![Event::Paste("计划内".into())]);
    let width = |ui: &HierarchyUi<'_>| {
        egui::containers::panel::PanelState::load(&ui.ctx, egui::Id::new("work-left"))
            .unwrap()
            .size()
            .x
    };
    ui.frame(vec![]);
    let start = width(&ui);
    for escape in [true, false] {
        let edge = pos2(519., 285.);
        let dest = edge + vec2(66., 0.);
        press(&mut ui, edge, dest);
        ui.frame(vec![]);
        let wider = width(&ui);
        assert!(wider > start + 48., "未改变左栏尺寸 {wider:?} {start:?}");
        cancel(&mut ui, dest, escape);
        let restored = ui.frame(vec![]);
        assert_eq!(width(&ui), start, "未恢复原工具栏宽度");
        text(&restored, "计划内");
        assert_eq!(ui.app.state.selected(), Some(id));
        assert!(!ui.app.state.is_dirty());
    }
}
