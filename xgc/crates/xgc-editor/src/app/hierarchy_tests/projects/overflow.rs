//! 拥挤时仍应看得见当前工具和草稿，切换只作用于指针所在的组。
use super::super::focus::tap;
use super::{click, egui, fs, static_project, text, visible_text, EditorState, HierarchyUi};
use crate::app::{windows::Tab, EditorApp};

fn many(app: &mut EditorApp<'_>) {
    for tab in [
        Tab::Preferences,
        Tab::Project,
        Tab::Stats,
        Tab::Profiler,
        Tab::Occlusion,
        Tab::Gizmos,
        Tab::Animation,
        Tab::Animator,
        Tab::Lighting,
        Tab::Mixer,
        Tab::Curves,
        Tab::Timeline,
        Tab::Loading,
        Tab::MaterialPlan,
        Tab::ReplayReview,
        Tab::PrefabReview,
        Tab::Dependencies,
        Tab::Import,
        Tab::Changes,
        Tab::Scenes,
    ] {
        app.request_tab(tab);
    }
}

#[test]
fn crowded_tabs_preserve_room_for_the_draft_and_reach_hidden_tools() {
    let project = static_project();
    let file = project.0.join("project.xgc");
    let before = fs::read(&file).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    for label in ["Preferences", "Dock Left"] {
        click(&mut ui, label);
    }
    ui.frame(vec![]);
    many(&mut ui.app);
    click(&mut ui, "New scene name (optional)");
    ui.frame(vec![egui::Event::Paste("临时关".into())]);
    let screen = ui.frame(vec![]);
    let title = text(&screen, "Scene List");
    let save = text(&screen, "Save and Add");
    assert!(
        title.y < 128. && save.y < 180.,
        "Scene List {title:?} Save {save:?}"
    );
    for (query, label, body) in [
        ("pref", "Editor Preferences", "Language"),
        ("scene list", "Scene List", "临时关"),
    ] {
        click(&mut ui, "All Tabs");
        click(&mut ui, "Search tabs");
        ui.frame(vec![egui::Event::Text(query.into())]);
        click(&mut ui, label);
        let screen = ui.frame(vec![]);
        text(&screen, body);
        assert!(visible_text(&screen, "Search tabs").is_none());
    }
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(file).unwrap(), before);
}

fn page(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL,
    }
}

#[test]
fn crowded_tabs_keys_skip_inputs_and_only_change_the_hovered_group() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    for label in ["Preferences", "Dock Left"] {
        click(&mut ui, label);
    }
    ui.frame(vec![]);
    many(&mut ui.app);
    click(&mut ui, "New scene name (optional)");
    ui.frame(vec![egui::Event::Paste("键盘草稿".into())]);
    let hover = egui::Event::PointerMoved(egui::pos2(44., 330.));
    ui.frame(vec![hover.clone(), page(egui::Key::PageDown)]);
    text(&ui.frame(vec![]), "键盘草稿");
    ui.click(egui::pos2(44., 330.));
    ui.frame(vec![hover.clone(), page(egui::Key::PageDown)]);
    text(&ui.frame(vec![]), "Language");
    ui.frame(vec![
        egui::Event::PointerMoved(egui::pos2(920., 330.)),
        page(egui::Key::PageUp),
    ]);
    text(&ui.frame(vec![]), "Language");
    ui.frame(vec![hover, page(egui::Key::PageUp)]);
    text(&ui.frame(vec![]), "键盘草稿");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn crowded_tabs_arrows_and_dragging_across_the_hidden_range_keep_the_original_tab() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    for label in ["Preferences", "Dock Left"] {
        click(&mut ui, label);
    }
    ui.frame(vec![]);
    many(&mut ui.app);
    click(&mut ui, "New scene name (optional)");
    ui.frame(vec![egui::Event::Paste("不丢".into())]);
    let screen = ui.frame(vec![]);
    let all = text(&screen, "All Tabs");
    let previous = all - egui::vec2(76., 0.);
    let next = all - egui::vec2(47., 0.);
    ui.click(next);
    text(&ui.frame(vec![]), "Language");
    ui.click(previous);
    text(&ui.frame(vec![]), "不丢");
    // 持续悬停直到翻出之前隐藏的另一页。中途取消应立即回到当前草稿。
    for cancel in [true, false] {
        let origin = text(&ui.frame(vec![]), "Scene List");
        ui.frame(vec![egui::Event::PointerMoved(origin)]);
        ui.button(origin, true);
        ui.frame(vec![egui::Event::PointerMoved(
            origin - egui::vec2(16., 0.),
        )]);
        ui.frame(vec![egui::Event::PointerMoved(previous)]);
        let time = ui.ctx.input(|i| i.time);
        for offset in 1..=3 {
            ui.input(egui::RawInput {
                time: Some(time + offset as f64 * 0.52),
                ..Default::default()
            });
        }
        let screen = ui.frame(vec![]);
        text(&screen, "不丢");
        assert!(visible_text(&screen, "Scene List").is_none());
        let end = text(&screen, "Prefab Review") - egui::vec2(8., 0.);
        ui.frame(vec![egui::Event::PointerMoved(end)]);
        if cancel {
            ui.frame(vec![super::super::key(egui::Key::Escape)]);
        }
        ui.button(end, false);
        ui.frame(vec![]);
        let screen = ui.frame(vec![]);
        let title = text(&screen, "Scene List");
        if cancel {
            assert!(text(&screen, "Scene Changes").x < title.x);
        } else {
            assert!(title.x < text(&screen, "Prefab Review").x);
        }
        text(&screen, "不丢");
    }
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn crowded_tabs_escape_retry_and_enter_only_open_unambiguous_matches() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    many(&mut ui.app);
    click(&mut ui, "New scene name (optional)");
    ui.frame(vec![egui::Event::Paste("不保存".into())]);
    click(&mut ui, "All Tabs");
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Text("nonexistent".into())]);
    text(&ui.frame(vec![]), "No matching tabs");
    ui.frame(vec![super::super::key(egui::Key::Escape)]);
    let screen = ui.frame(vec![]);
    assert!(visible_text(&screen, "No matching tabs").is_none());
    text(&screen, "不保存");
    click(&mut ui, "All Tabs");
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Text("pref".into())]);
    ui.frame(vec![super::super::key(egui::Key::Enter)]);
    text(&ui.frame(vec![]), "不保存");
    assert!(ui.app.windows.visible(Tab::Scenes));
    ui.frame(vec![super::super::key(egui::Key::Escape)]);
    ui.frame(vec![]);
    click(&mut ui, "All Tabs");
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Text("preferences".into())]);
    ui.frame(vec![super::super::key(egui::Key::Enter)]);
    text(&ui.frame(vec![]), "Language");
    assert!(!ui.app.can_leave_project());
    text(&ui.frame(vec![]), "不保存");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn crowded_tabs_unresolved_enter_keeps_delete_and_letters_in_search() {
    use super::super::key;
    use egui::Key;
    for (query, rest, expected) in [("scen", "e", "scene"), ("missing", "e", "missinge")] {
        let tmp = static_project();
        let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
        let id = ui
            .app
            .state
            .entities()
            .iter()
            .find(|e| e.id.raw() == 22)
            .unwrap()
            .id;
        ui.app.state.select(Some(id));
        let before = ui.app.state.world().world_data();
        let mode = ui.app.gizmo_mode;
        many(&mut ui.app);
        click(&mut ui, "New scene name (optional)");
        ui.frame(vec![egui::Event::Paste("行星".into())]);
        click(&mut ui, "All Tabs");
        ui.frame(vec![]);
        ui.frame(vec![egui::Event::Text(query.into())]);
        ui.frame(tap(Key::Enter));
        let screen = ui.frame(vec![]);
        text(&screen, query);
        ui.frame(tap(Key::Delete));
        assert_eq!(
            ui.app.state.selected(),
            Some(id),
            "{query} 回车后 Delete 影响了场景选择"
        );
        assert_eq!(ui.app.state.world().world_data(), before);
        ui.frame(vec![key(Key::E), egui::Event::Text(rest.into())]);
        assert_eq!(ui.app.gizmo_mode, mode, "搜索时误切了场景工具");
        let screen = ui.frame(vec![]);
        assert!(
            visible_text(&screen, expected).is_some(),
            "按 Enter 后不能续写 {expected}"
        );
        ui.frame(tap(Key::Escape));
        let screen = ui.frame(vec![]);
        text(&screen, "行星");
        assert!(visible_text(&screen, expected).is_none());
        assert_eq!(ui.app.state.selected(), Some(id));
        assert!(!ui.app.state.is_dirty());
    }
}

#[test]
fn window_menu_keeps_keyboard_away_from_selected_scene_object() {
    use egui::Key;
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
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn crowded_tabs_at_three_widths() {
    use super::super::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dawn = root.parent().unwrap().join("Dawnline");
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let now = Instant::now();
        let mut frame = frames_at(w, h, || now);
        let mut app = EditorApp::new(EditorState::load(&dawn, false).unwrap(), Default::default());
        let config = crate::scratch::Scratch::new();
        let layout = config.0.join("layout.json");
        app.enable_layouts(layout.clone());
        let before = app.state.world().world_data();
        let shot = |name: &str| out.join(format!("{name}-{w}.png"));
        press(w, &mut frame, &mut app, "Hood", None);
        let selected = app.state.selected().unwrap();
        let tool = app.gizmo_mode;
        press(w, &mut frame, &mut app, "Window", Some(&shot("selected")));
        frame(&mut app, vec![], None);
        let menu = frame(&mut app, vec![], None).0;
        text(&menu, "Arrange Panels");
        frame(&mut app, tap(egui::Key::Delete), None);
        frame(&mut app, tap(egui::Key::E), None);
        let menu = frame(&mut app, vec![], Some(&shot("protected"))).0;
        text(&menu, "Arrange Panels");
        assert_eq!(app.gizmo_mode, tool);
        assert_eq!(app.state.world().world_data(), before);
        assert_eq!(app.state.selected(), Some(selected));
        frame(&mut app, tap(egui::Key::Escape), None);
        let normal = frame(&mut app, vec![], Some(&shot("dismissed"))).0;
        assert!(visible_text(&normal, "Arrange Panels").is_none());
        assert_eq!(app.state.selected(), Some(selected));
        for label in ["Preferences", "Dock Left"] {
            press(w, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        many(&mut app);
        press(w, &mut frame, &mut app, "New scene name (optional)", None);
        frame(&mut app, vec![egui::Event::Paste("雪山".into())], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("crowded")));
        text(&screen, "雪山");
        let title = text(&screen, "Scene List");
        let save = text(&screen, "Save and Add");
        assert!(
            title.y < 128. && save.y < 180.,
            "{w}: Scene List {title:?} Save {save:?}"
        );
        for button in ["Window", "Save Layout"] {
            press(w, &mut frame, &mut app, button, None);
        }
        frame(&mut app, vec![], None);
        let bytes = fs::read(layout).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("雪山"));
        fs::write(out.join(format!("crowded-{w}.json")), bytes).unwrap();
        press(w, &mut frame, &mut app, "All Tabs", None);
        press(w, &mut frame, &mut app, "Search tabs", Some(&shot("all")));
        frame(&mut app, vec![egui::Event::Text("pref".into())], None);
        for _ in 0..3 {
            frame(&mut app, vec![], None);
        }
        frame(&mut app, vec![], Some(&shot("search")));
        press(w, &mut frame, &mut app, "Editor Preferences", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("prefs")));
        text(&screen, "Language");
        press(w, &mut frame, &mut app, "All Tabs", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Search tabs",
            Some(&shot("open-tools")),
        );
        frame(&mut app, vec![egui::Event::Text("zzzzz".into())], None);
        let empty = frame(&mut app, vec![], Some(&shot("empty"))).0;
        text(&empty, "No matching tabs");
        frame(&mut app, vec![super::super::key(egui::Key::Escape)], None);
        press(w, &mut frame, &mut app, "All Tabs", None);
        frame(&mut app, vec![], None);
        frame(&mut app, vec![egui::Event::Text("scene".into())], None);
        for _ in 0..4 {
            frame(&mut app, vec![], None);
        }
        let results = frame(&mut app, vec![], Some(&shot("matches"))).0;
        text(&results, "Scene Loading");
        text(&results, "Scene Changes");
        text(&results, "Scene List");
        let badge = results
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == "Draft" => {
                    Some((t.pos + t.galley.rect.max.to_vec2(), item.clip_rect))
                }
                _ => None,
            })
            .unwrap();
        assert!(badge.1.contains(badge.0), "Draft 提示被裁切 {badge:?}");
        frame(&mut app, tap(egui::Key::Enter), None);
        frame(&mut app, tap(egui::Key::Delete), None);
        assert_eq!(app.state.selected(), Some(selected));
        assert_eq!(app.state.world().world_data(), before);
        frame(&mut app, vec![egui::Event::Text(" list".into())], None);
        text(&frame(&mut app, vec![], None).0, "scene list");
        press(
            w,
            &mut frame,
            &mut app,
            "Scene List",
            Some(&shot("draft-result")),
        );
        let screen = frame(&mut app, vec![], Some(&shot("return"))).0;
        text(&screen, "雪山");
        assert!(app.windows.visible(Tab::Scenes));
        press(w, &mut frame, &mut app, "Close", None);
        text(&frame(&mut app, vec![], None).0, "雪山");
        press(w, &mut frame, &mut app, "Dock Bottom", None);
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("bottom"))).0;
        text(&screen, "雪山");
        assert!(text(&screen, "Scene List").y > (h / 2) as f32);
        press(w, &mut frame, &mut app, "Cancel", None);
        text(&frame(&mut app, vec![], None).0, "Show Hierarchy");
        app.request_tab(Tab::Preferences);
        press(w, &mut frame, &mut app, "Play", None);
        assert!(app.game.focused);
        frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(egui::pos2(40., 210.)),
                page(egui::Key::PageDown),
            ],
            None,
        );
        assert!(app.windows.visible(Tab::Preferences));
        assert!(app.game.focused);
        for label in ["Pause", "Step", "All Tabs", "Search tabs"] {
            press(w, &mut frame, &mut app, label, None);
        }
        frame(
            &mut app,
            vec![egui::Event::Text("project settings".into())],
            None,
        );
        frame(&mut app, vec![super::super::key(egui::Key::Enter)], None);
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("paused"))).0;
        text(&screen, "Project name");
        assert!(app.windows.visible(Tab::Project));
        assert!(!app.game.focused);
        assert_eq!(app.state.play_log.step, 1);
        press(w, &mut frame, &mut app, "Stop", None);
        frame(&mut app, vec![], None);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}
