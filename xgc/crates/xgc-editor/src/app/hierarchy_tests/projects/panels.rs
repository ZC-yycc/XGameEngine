//! 通过工作区菜单检查专用面板的唯一实例和隐藏后的找回路径。
use super::{click, egui, enter, static_project, visible_text, EditorState, HierarchyUi, Scratch};

fn matches(screen: &egui::FullOutput, title: &str) -> Vec<egui::Pos2> {
    screen
        .shapes
        .iter()
        .filter_map(|item| {
            if let egui::Shape::Text(shape) = &item.shape {
                let pos = shape.pos + shape.galley.rect.center().to_vec2();
                if shape.galley.text() == title && item.clip_rect.contains(pos) {
                    return Some(pos);
                }
            }
            None
        })
        .collect()
}

fn unique(screen: &egui::FullOutput, label: &str) -> egui::Pos2 {
    let labels = matches(screen, label);
    assert_eq!(labels.len(), 1, "{label} 在 {labels:?}");
    labels[0]
}

pub(super) fn panel_button(screen: &egui::FullOutput, title: &str, action: &str) -> egui::Pos2 {
    let heading = unique(screen, "Arrange Panels");
    let labels = matches(screen, title)
        .into_iter()
        .filter(|p| p.y > heading.y && (p.x - heading.x).abs() < 42.)
        .collect::<Vec<_>>();
    matches(screen, action)
        .into_iter()
        .rev()
        .find(|p| labels.iter().any(|l| l.x < p.x && (l.y - p.y).abs() < 5.))
        .unwrap_or_else(|| panic!("面板 {title} 缺少 {action}"))
}

pub(in crate::app::hierarchy_tests) fn arrange(
    ui: &mut HierarchyUi<'_>,
    title: &str,
    action: &str,
) {
    click(ui, "Window");
    ui.frame(vec![]);
    ui.frame(vec![]);
    let out = ui.frame(vec![]);
    unique(&out, "Arrange Panels");
    let p = panel_button(&out, title, action);
    ui.frame(vec![egui::Event::PointerMoved(p)]);
    ui.click(p);
    ui.frame(vec![]);
}

#[test]
fn resident_panels_tree_and_inspector_can_move_hide_and_restore() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    ui.app.state.select(Some(ui.app.state.entities()[0].id));
    let active = ui.app.state.selected();
    click(&mut ui, "Search objects");
    enter(&mut ui, "Plat");
    arrange(&mut ui, "Hierarchy", "Right");
    let screen = ui.frame(vec![]);
    assert!(unique(&screen, "Plat").x > 900.);
    arrange(&mut ui, "Inspector", "Bottom");
    let screen = ui.frame(vec![]);
    assert_eq!(ui.app.state.selected(), active);
    assert!(ui.app.windows.visible(crate::app::windows::Tab::Inspector));
    assert!(unique(&screen, "Search properties").y > 370.);
    unique(&screen, "Plat");
    arrange(&mut ui, "Hierarchy", "Maximize");
    let screen = ui.frame(vec![]);
    unique(&screen, "Plat");
    assert!(visible_text(&screen, "Perspective").is_none());
    click(&mut ui, "Restore");
    arrange(&mut ui, "Inspector", "Close");
    assert!(visible_text(&ui.frame(vec![]), "Search properties").is_none());
    arrange(&mut ui, "Hierarchy", "Home");
    arrange(&mut ui, "Inspector", "Home");
    let screen = ui.frame(vec![]);
    assert!(unique(&screen, "Plat").x < 300.);
    assert!(unique(&screen, "Search properties").x > 930.);
    assert_eq!(active, ui.app.state.selected());
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn resident_panels_asset_browser_and_log_follow_their_tabs_and_footer_actions() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    arrange(&mut ui, "Content Browser", "Right");
    let screen = ui.frame(vec![]);
    assert!(unique(&screen, "Search assets").x > 740.);
    unique(&screen, "Audio");
    click(&mut ui, "Search assets");
    enter(&mut ui, "needle");
    arrange(&mut ui, "Play Log", "Bottom");
    let out = ui.frame(vec![]);
    unique(&out, "needle");
    unique(&out, "Search logs");
    click(&mut ui, "Search logs");
    enter(&mut ui, "log filter");
    arrange(&mut ui, "Play Log", "Right");
    let out = ui.frame(vec![]);
    assert!(visible_text(&out, "needle").is_none());
    assert!(unique(&out, "log filter").x > 740.);
    click(&mut ui, "Content Browser");
    let out = ui.frame(vec![]);
    unique(&out, "needle");
    assert!(visible_text(&out, "log filter").is_none());
    click(&mut ui, "Show Inspector");
    click(&mut ui, "Play Log");
    unique(&ui.frame(vec![]), "log filter");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn resident_panels_personal_layout_preserves_hidden_and_moved_windows() {
    let tmp = static_project();
    let location = Scratch::new();
    let open = || {
        let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1920);
        ui.app.enable_layouts(location.0.join("layout.json"));
        ui.frame(vec![]);
        ui
    };
    let mut ui = open();
    arrange(&mut ui, "Hierarchy", "Close");
    arrange(&mut ui, "Inspector", "Bottom");
    arrange(&mut ui, "Play Log", "Right");
    click(&mut ui, "Window");
    click(&mut ui, "Save Layout");
    ui.frame(vec![]);
    let mut ui = open();
    let out = ui.frame(vec![]);
    assert!(visible_text(&out, "Search objects").is_none());
    assert!(unique(&out, "Search logs").x > 1350.);
    assert!(unique(&out, "Select an object to inspect").y > 390.);
    click(&mut ui, "Window");
    click(&mut ui, "Reset Layout");
    let out = ui.frame(vec![]);
    unique(&out, "Search objects");
    unique(&out, "Select an object to inspect");
    assert!(visible_text(&out, "Search logs").is_none());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn resident_panels_at_three_widths() {
    use super::super::gpu::{frames_at, press};
    use crate::app::EditorApp;
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let entity = app.state.entities()[0].id;
        app.state.select(Some(entity));
        for (panel, action, shot) in [
            ("Hierarchy", "Right", "tree"),
            ("Inspector", "Bottom", "inspector"),
            ("Inspector", "Maximize", "maximize"),
            ("Content Browser", "Right", "assets"),
            ("Play Log", "Bottom", "log"),
            ("Play Log", "Right", "log-side"),
        ] {
            press(width, &mut frame, &mut app, "Window", None);
            frame(&mut app, vec![], None);
            frame(&mut app, vec![], None);
            let menu = out.join(format!("menu-{shot}-{width}.png"));
            let (screen, _) = frame(&mut app, vec![], Some(menu.as_path()));
            let p = panel_button(&screen, panel, action);
            frame(&mut app, vec![egui::Event::PointerMoved(p)], None);
            for pressed in [true, false] {
                frame(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(p),
                        egui::Event::PointerButton {
                            pos: p,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    None,
                );
            }
            frame(&mut app, vec![], None);
            let file = out.join(format!("{shot}-{width}.png"));
            let (out, _) = frame(&mut app, vec![], Some(&file));
            unique(
                &out,
                match panel {
                    "Hierarchy" => "Search objects",
                    "Inspector" => "Search properties",
                    "Content Browser" => "Search assets",
                    _ => "Search logs",
                },
            );
            if action == "Maximize" {
                press(width, &mut frame, &mut app, "Restore", None);
            }
        }
        assert_eq!(app.state.selected(), Some(entity));
        assert_eq!(app.state.world().world_data(), before);
    }
}

#[test]
fn resident_panels_home_shortcut_follows_the_pointer_and_preserves_queries() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    if visible_text(&ui.frame(vec![]), "Search assets").is_none() {
        click(&mut ui, "Content Browser");
    }
    click(&mut ui, "Play Log");
    for title in [
        "Search objects",
        "Search logs",
        "Search assets",
        "Select an object to inspect",
    ] {
        let pos = unique(&ui.frame(vec![]), title);
        ui.frame(vec![egui::Event::PointerMoved(pos)]);
        let mut shortcut = super::super::key(egui::Key::Space);
        if let egui::Event::Key { modifiers, .. } = &mut shortcut {
            *modifiers = egui::Modifiers::SHIFT;
        }
        ui.input(egui::RawInput {
            modifiers: egui::Modifiers::SHIFT,
            events: vec![shortcut],
            ..Default::default()
        });
        let screen = ui.frame(vec![]);
        unique(&screen, title);
        unique(&screen, "Restore");
        click(&mut ui, "Restore");
        unique(&ui.frame(vec![]), "Perspective");
    }
    click(&mut ui, "Search objects");
    enter(&mut ui, "Plat");
    let mut shortcut = super::super::key(egui::Key::Space);
    if let egui::Event::Key { modifiers, .. } = &mut shortcut {
        *modifiers = egui::Modifiers::SHIFT;
    }
    ui.input(egui::RawInput {
        modifiers: egui::Modifiers::SHIFT,
        events: vec![shortcut, egui::Event::Text(" ".into())],
        ..Default::default()
    });
    assert_eq!(ui.app.object_query, "Plat ");
    unique(&ui.frame(vec![]), "Perspective");
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn resident_panels_window_menu_at_minimum_height() {
    use super::super::gpu::{frames_at, pointer, press};
    use crate::app::EditorApp;
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [
        (960, 600),
        (1280, 600),
        (1280, 679),
        (1280, 680),
        (1280, 720),
        (1440, 900),
        (1920, 1080),
    ] {
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        press(w, &mut frame, &mut app, "Window", None);
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], None);
        let file = out.join(format!("window-{w}x{h}.png"));
        let (menu, _) = frame(&mut app, vec![], Some(&file));
        let first = matches(&menu, "Scene").into_iter().last().unwrap();
        let last = panel_button(&menu, "Play Log", "Close");
        let window = unique(&menu, "Window");
        eprintln!("{w}x{h} Window {window:?}, Scene {first:?}, Close {last:?}");
        assert!(
            first.y >= window.y + 22. && last.y + 11. <= h as f32,
            "首尾行必须完整显示，菜单不得挡住 Window 按钮"
        );
        unique(&menu, "Drag a panel title to a highlighted dock");
        press(w, &mut frame, &mut app, "Window", None);
        assert!(matches(&frame(&mut app, vec![], None).0, "Arrange Panels").is_empty());
        press(w, &mut frame, &mut app, "Window", None);
        frame(&mut app, vec![], None);
        let dock = panel_button(&frame(&mut app, vec![], None).0, "Play Log", "Bottom");
        frame(&mut app, vec![egui::Event::PointerMoved(dock)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(dock, down)], None);
        }
        unique(&frame(&mut app, vec![], None).0, "Search logs");
        for item in ["Window", "Game"] {
            press(w, &mut frame, &mut app, item, None);
        }
        unique(&frame(&mut app, vec![], None).0, "Game");
        assert_eq!(before, app.state.world().world_data());
    }
}
