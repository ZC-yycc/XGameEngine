//! 工作区反馈来自当前工程和资源索引，折叠时不额外扫描磁盘。
use super::super::{expected_project_path, key, EntityId};
use super::{
    click, egui, fs, static_project, text, visible_text, EditorState, HierarchyUi, Scratch,
};

fn space(shift: bool, down: bool) -> egui::Event {
    let mut key = key(egui::Key::Space);
    if let egui::Event::Key {
        modifiers, pressed, ..
    } = &mut key
    {
        *pressed = down;
        *modifiers = egui::Modifiers {
            command: true,
            ctrl: true,
            shift,
            ..Default::default()
        };
    }
    key
}

fn toggle(ui: &mut HierarchyUi<'_>, shift: bool) {
    ui.input(egui::RawInput {
        events: vec![space(shift, true)],
        modifiers: egui::Modifiers {
            command: true,
            ctrl: true,
            shift,
            ..Default::default()
        },
        ..Default::default()
    });
    ui.frame(vec![space(shift, false)]);
}

#[test]
fn compact_project_bar_copies_the_exact_unabridged_path_at_all_widths() {
    let tmp = Scratch::new();
    let parent = tmp.0.join("共同的制作目录".repeat(10)).join("作品甲");
    fs::create_dir_all(&parent).unwrap();
    let root = parent.join("跳台 试作");
    xgc_store::ProjectSession::create(&root, "Main", &xgc_world::World::new(), &[]).unwrap();
    for width in [1280, 1440, 1920] {
        let mut ui = HierarchyUi::with_state(EditorState::open(&root).unwrap(), width);
        ui.frame(vec![]);
        let output = ui.frame(vec![]);
        #[cfg(windows)]
        assert!(text(&output, "Export Game").x < width as f32);
        let short = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.pos.y < 36. && t.galley.text().contains("跳台 试作") => {
                    Some(t.galley.text().to_owned())
                }
                _ => None,
            })
            .unwrap();
        assert!(short.contains('…'));
        assert_eq!(
            click(&mut ui, &short).platform_output.copied_text,
            expected_project_path(&root).to_str().unwrap()
        );
        assert!(!ui.app.state.is_dirty());
    }
}

#[test]
fn content_shortcut_and_counts_follow_the_last_explicit_scan() {
    let tmp = static_project();
    let scripts = tmp.0.join("Scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(scripts.join("one.lua"), "").unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let screen = ui.frame(vec![]);
    text(&screen, "Ctrl+Space");
    text(&screen, "Not indexed");
    assert!(ui.app.assets.is_none());
    toggle(&mut ui, false);
    text(&ui.frame(vec![]), "1 asset");
    toggle(&mut ui, false);
    fs::write(scripts.join("two.lua"), "").unwrap();
    let screen = ui.frame(vec![]);
    assert!(visible_text(&screen, "Search assets").is_none());
    text(&screen, "1 asset");
    click(&mut ui, "Ctrl+Space");
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "2 assets");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn ctrl_shift_space_does_not_toggle_the_browser() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.frame(vec![]);
    toggle(&mut ui, true);
    assert!(ui.app.assets.is_none());
    assert!(visible_text(&ui.frame(vec![]), "Search assets").is_none());
}

#[test]
fn level_layout_shares_one_column_and_preserves_selection_and_the_scene_list_draft() {
    use crate::app::windows::Tab;
    let tmp = static_project();
    let config = Scratch::new();
    let layout = config.0.join("layout.json");
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.app.enable_layouts(layout.clone());
    let id = EntityId::from_raw(13);
    ui.app.state.select(Some(id));
    for label in [
        "Scenes",
        "Include",
        "Window",
        "Debug Layout",
        "Window",
        "Level Layout",
    ] {
        click(&mut ui, label);
    }
    let screen = ui.frame(vec![]);
    for label in [
        "Hierarchy",
        "Inspector",
        "Search objects",
        "Scene List draft",
        "Search assets",
    ] {
        text(&screen, label);
    }
    assert!(visible_text(&screen, "Search logs").is_none());
    assert!(visible_text(&screen, "Game").is_none());
    click(&mut ui, "Inspector");
    text(&ui.frame(vec![]), "Search properties");
    assert_eq!(ui.app.state.selected(), Some(id));
    click(&mut ui, "Window");
    click(&mut ui, "Save Layout");
    ui.frame(vec![]);
    assert!(ui.app.windows.pending_order());
    click(&mut ui, "Scene List draft");
    text(&ui.frame(vec![]), "Exclude");
    click(&mut ui, "Cancel");
    let mut other = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    other.app.enable_layouts(layout);
    other.frame(vec![]);
    assert!(other.app.windows.visible(Tab::Inspector));
    assert!(other.app.windows.docked(Tab::Hierarchy));
    click(&mut other, "Window");
    click(&mut other, "Reset Layout");
    other.frame(vec![]);
    assert!(!other.app.windows.docked(Tab::Hierarchy));
}

#[test]
#[ignore = "需要 GPU 和 XGC_SAVE_PROJECT，只读打开 XGame 并验证折叠后的场景命中"]
fn level_layout_and_content_toggle_at_three_widths() {
    use super::super::{
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| dir.join(format!("{tag}-{w}.png"));
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let world = app.state.world().world_data();
        let mut frame = frames_at(w, h, std::time::Instant::now);
        frame(&mut app, vec![], None);
        let (_, home) = frame(&mut app, vec![], None);
        press(w, &mut frame, &mut app, "Window", None);
        press(w, &mut frame, &mut app, "Level Layout", Some(&shot("menu")));
        for _ in 0..8 {
            frame(&mut app, vec![], None);
        }
        let (screen, level) = frame(&mut app, vec![], Some(&shot("level")));
        text(&screen, "Search assets");
        text(&screen, "Search objects");
        assert!(level.width() > home.width() + 50., "{home:?} -> {level:?}");
        for _ in 0..5 {
            frame(&mut app, vec![space(false, true)], None);
            frame(&mut app, vec![space(false, false)], None);
        }
        let (screen, rect) = frame(&mut app, vec![], Some(&shot("closed")));
        assert!(visible_text(&screen, "Search assets").is_none());
        text(
            &screen,
            &format!("{} assets", app.assets.as_ref().unwrap().len()),
        );
        let camera = app.orbit.view(app.viewport.as_ref().unwrap().size);
        let p = rect.min
            + egui::Vec2::from(
                crate::gizmo::project(camera.0, [0., 1., 0.], [rect.width(), rect.height()])
                    .unwrap(),
            );
        frame(&mut app, vec![egui::Event::PointerMoved(p)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(p, down)], None);
        }
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(16)));
        press(w, &mut frame, &mut app, "Inspector", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("picked")));
        text(&screen, "Search properties");
        assert!(
            !app.windows.maximized(),
            "选场景对象后快速点一次 Inspector，不能当作双击页签"
        );
        assert_eq!(app.state.world().world_data(), world);
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn disabled_edit_and_step_buttons_explain_the_relevant_state() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let hint = |ui: &mut HierarchyUi<'_>, label: &str, reason: &str| {
        // 到下一控件的移动若距上次点击不足 100 ms，egui 当作点击后的抖动，不显示提示。
        let time = ui.ctx.input(|i| i.time) + 0.25;
        let pos = text(
            &ui.input(egui::RawInput {
                time: Some(time),
                ..Default::default()
            }),
            label,
        );
        for dx in [36., 24., 12., 0.] {
            ui.frame(vec![egui::Event::PointerMoved(pos + egui::vec2(dx, 0.))]);
        }
        let time = ui.ctx.input(|i| i.time) + 1.;
        ui.input(egui::RawInput {
            time: Some(time),
            ..Default::default()
        });
        for _ in 0..3 {
            ui.frame(vec![]);
        }
        text(&ui.frame(vec![]), reason);
        ui.frame(vec![egui::Event::PointerGone]);
        let time = ui.ctx.input(|i| i.time) + 1.;
        ui.input(egui::RawInput {
            time: Some(time),
            ..Default::default()
        });
    };
    ui.app.state.select(None);
    hint(&mut ui, "Undo", "No edits to undo");
    hint(&mut ui, "Delete", "Select an object first");
    hint(&mut ui, "Step", "Start Play and pause to step");
    click(&mut ui, "Play");
    assert!(ui.app.state.is_playing(), "{:?}", ui.app.status);
    hint(
        &mut ui,
        "Play copy",
        "Temporary simulation. Stop to return to your edits.",
    );
    hint(&mut ui, "Step", "Pause to step one frame");
    click(&mut ui, "Pause");
    click(&mut ui, "Step");
    assert!(ui.app.state.is_paused());
    click(&mut ui, "Stop");
    assert!(!ui.app.state.is_playing() && !ui.app.state.is_dirty());
}

#[test]
fn only_two_releases_on_the_same_tab_toggle_zoom() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Window");
    click(&mut ui, "Level Layout");
    let wait = |ui: &mut HierarchyUi<'_>| {
        let time = ui.ctx.input(|i| i.time) + 0.6;
        ui.input(egui::RawInput {
            time: Some(time),
            ..Default::default()
        });
    };
    wait(&mut ui);
    click(&mut ui, "Hierarchy");
    click(&mut ui, "Inspector");
    ui.frame(vec![]);
    assert!(!ui.app.windows.maximized(), "切换页签不能最大化");
    click(&mut ui, "Inspector");
    ui.frame(vec![]);
    assert!(ui.app.windows.maximized(), "同一页签双击应当最大化");
    wait(&mut ui);
    click(&mut ui, "Inspector");
    click(&mut ui, "Inspector");
    ui.frame(vec![]);
    assert!(!ui.app.windows.maximized(), "再次双击恢复原位");
    wait(&mut ui);
    let p = text(&ui.frame(vec![]), "Inspector");
    let mut taps = vec![egui::Event::PointerMoved(p)];
    for down in [true, false, true, false] {
        taps.push(super::super::gpu::pointer(p, down));
    }
    ui.frame(taps);
    ui.frame(vec![]);
    assert!(ui.app.windows.maximized(), "同一帧收到两次点击也只切换一次");
}

#[test]
#[ignore = "需要 GPU，核对快速切换对象后的实际机位"]
fn changing_rows_quickly_does_not_focus_the_second_branch() {
    use super::super::{
        gpu::{frames, press},
        EditorApp,
    };
    let tmp = static_project();
    let mut app = EditorApp::new(EditorState::open(&tmp.0).unwrap(), Default::default());
    let mut frame = frames(1280);
    frame(&mut app, vec![], None);
    let view = app.orbit.view([640, 360]);
    press(1280, &mut frame, &mut app, "Platform", None);
    // 选中后属性栏也会显示名称。第二次直接点第一次命中的行坐标。
    let p = text(&frame(&mut app, vec![], None).0, "Pillar");
    assert!(p.x < 300.);
    let taps = || {
        [
            vec![egui::Event::PointerMoved(p)],
            vec![super::super::gpu::pointer(p, true)],
            vec![super::super::gpu::pointer(p, false)],
        ]
    };
    for e in taps() {
        frame(&mut app, e, None);
    }
    frame(&mut app, vec![], None);
    assert_eq!(app.state.selected(), Some(EntityId::from_raw(22)));
    assert_eq!(
        app.orbit.view([640, 360]),
        view,
        "连续点不同对象不能改变机位"
    );
    for e in taps() {
        frame(&mut app, e, None);
    }
    frame(&mut app, vec![], None);
    assert_ne!(app.orbit.view([640, 360]), view);
}
