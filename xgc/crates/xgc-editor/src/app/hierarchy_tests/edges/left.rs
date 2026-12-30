//! 用鼠标在三个工具区之间移动窗口，检查回到原处时实际显示的内容和写入目标。
use super::{drag_to, egui, static_project, text, visible_text, EditorState, HierarchyUi};
use crate::app::hierarchy_tests::{projects::panels::arrange, unsaved::click};
use crate::scratch::Scratch;
use std::fs;

#[test]
fn left_dock_scene_list_draft_survives_hide_resize_and_cancel() {
    let project = static_project();
    let file = project.0.join("project.xgc");
    let before = fs::read(&file).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    let id = ui.app.state.entities()[0].id;
    ui.app.state.select(Some(id));
    click(&mut ui, "Search objects");
    ui.frame(vec![egui::Event::Text("Plat".into())]);
    for label in ["Scenes", "New scene name (optional)"] {
        click(&mut ui, label);
    }
    ui.frame(vec![egui::Event::Paste("左侧关卡".into())]);
    let origin = text(&ui.frame(vec![]), "Scene List");
    let left = egui::pos2(15., 285.);
    drag_to(&mut ui, origin, left, true);
    assert!(text(&ui.frame(vec![]), "Scene List").y > 300.);
    drag_to(&mut ui, origin, left, false);
    let screen = ui.frame(vec![]);
    let pos = text(&screen, "Scene List");
    assert!(pos.x < 130. && pos.y < 130., "没有在左边建立工具区 {pos:?}");
    text(&screen, "左侧关卡");
    assert!(visible_text(&screen, "Search objects").is_none());
    click(&mut ui, "Show Hierarchy");
    text(&ui.frame(vec![]), "Plat");
    click(&mut ui, "Scene List draft");
    for label in ["Maximize", "Restore"] {
        click(&mut ui, label);
        text(&ui.frame(vec![]), "左侧关卡");
    }
    ui.width = 960;
    ui.frame(vec![]);
    let narrow = ui.frame(vec![]);
    text(&narrow, "左侧关卡");
    text(&narrow, "Plat");
    assert!(text(&narrow, "Scene List").y > 300.);
    ui.width = 1280;
    ui.frame(vec![]);
    assert!(text(&ui.frame(vec![]), "Scene List").y < 130.);
    click(&mut ui, "Cancel");
    assert_eq!(ui.app.state.selected(), Some(id));
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn left_dock_source_return_restores_all_groups_and_draft_after_widening() {
    let (_tmp, mut ui) = super::super::audio::workspace("Beep.wav");
    ui.width = 1920;
    for label in [
        "Preferences",
        "Scenes",
        "Window",
        "Project Settings",
        "Scene List",
        "Dock Left",
        "Dock Right",
        "New scene name (optional)",
    ] {
        click(&mut ui, label);
    }
    ui.frame(vec![egui::Event::Paste("新关卡".into())]);
    text(&ui.frame(vec![]), "新关卡");
    for width in [960, 1920] {
        ui.width = 960;
        ui.frame(vec![]);
        ui.app.refresh_assets();
        ui.app.visit_source("Resources/Beep.wav".into());
        ui.frame(vec![]);
        ui.width = width;
        ui.frame(vec![]);
        click(&mut ui, "Back to Assets");
        ui.width = 1920;
        ui.frame(vec![]);
        let screen = ui.frame(vec![]);
        for label in ["新关卡", "Build order", "Project name", "Language"] {
            text(&screen, label);
        }
    }
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn left_dock_three_tool_groups_restore_without_crossed_targets() {
    let project = static_project();
    let config = Scratch::new();
    let path = config.0.join("layout.json");
    let open = |width| {
        let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), width);
        ui.app.enable_layouts(path.clone());
        ui.frame(vec![]);
        ui
    };
    let mut ui = open(1920);
    for label in [
        "Preferences",
        "Scenes",
        "Window",
        "Project Settings",
        "Scene List",
        "Dock Left",
        "Dock Right",
    ] {
        click(&mut ui, label);
    }
    let check = |screen: &egui::FullOutput| {
        assert!(text(screen, "Scene List").x < 125. && text(screen, "Scene List").y < 130.);
        assert!(text(screen, "Project Settings").x > 900.);
        assert!(text(screen, "Editor Preferences").y > 300.);
        text(screen, "Language");
        text(screen, "Build order");
        text(screen, "Project name");
        text(screen, "View");
    };
    check(&ui.frame(vec![]));
    for label in ["Window", "Save Layout"] {
        click(&mut ui, label);
    }
    ui.frame(vec![]);
    // Windows 启动时会先以默认 1280 宽度绘制，随后恢复用户窗口尺寸。
    let wide = text(&ui.frame(vec![]), "Project Settings");
    let mut ui = open(1280);
    assert!(text(&ui.frame(vec![]), "Project Settings").x < 960.);
    ui.width = 1920;
    ui.frame(vec![]);
    assert_eq!(text(&ui.frame(vec![]), "Project Settings"), wide);
    // 用户在尺寸受限时仍可主动缩小工具区。之后放大窗口不能撤销这次拖动。
    ui.width = 1280;
    ui.frame(vec![]);
    let edge = egui::pos2(810., 240.);
    drag_to(&mut ui, edge, edge + egui::vec2(12., 0.), false);
    ui.width = 1920;
    ui.frame(vec![]);
    let moved = text(&ui.frame(vec![]), "Project Settings");
    assert_eq!(moved.x - wide.x, 62.);
    let mut ui = open(960);
    for (tab, body) in [
        ("Scene List", "Build order"),
        ("Project Settings", "Project name"),
        ("Editor Preferences", "Language"),
    ] {
        click(&mut ui, tab);
        text(&ui.frame(vec![]), body);
    }
    ui.width = 1920;
    ui.frame(vec![]);
    check(&ui.frame(vec![]));
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn left_dock_scene_controls_stay_beside_the_correct_file_in_a_short_group() {
    let project = static_project();
    let file = project.0.join("project.xgc");
    let mut manifest = xgc_store::load_project(&file).unwrap();
    manifest.scene_catalog.build_order = vec!["showcase.json".into(), "empty.json".into()];
    xgc_store::save_project(&file, &manifest).unwrap();
    let before = fs::read(&file).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    for label in [
        "Preferences",
        "Scenes",
        "Window",
        "Project Settings",
        "Scene List",
        "Dock Left",
        "Dock Right",
    ] {
        click(&mut ui, label);
    }
    for (a, b) in [
        ("showcase.json", "empty.json"),
        ("empty.json", "showcase.json"),
    ] {
        let mut screen = ui.frame(vec![]);
        // 状态栏也显示当前文件名，只检查左侧列表的可见文字。
        screen
            .shapes
            .retain(|item| item.clip_rect.right() < 480. && item.clip_rect.bottom() < 420.);
        let first = text(&screen, a);
        let down = text(&screen, "Down");
        assert!(
            (down.y - first.y).abs() <= 32.,
            "{a} {first:?} Down {down:?}"
        );
        assert!(text(&screen, b).y > down.y);
        let startup = text(&screen, "Set Startup");
        assert!((startup.y - text(&screen, "empty.json").y).abs() <= 32.);
        click(&mut ui, "Down");
    }
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn left_dock_arrange_inspector_then_reveal_hierarchy() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    arrange(&mut ui, "Inspector", "Left");
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Select an object to inspect").x < 500.);
    assert!(visible_text(&screen, "Search objects").is_none());
    ui.app.show_tree();
    text(&ui.frame(vec![]), "Search objects");
    arrange(&mut ui, "Inspector", "Home");
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Select an object to inspect").x > 960.);
    text(&screen, "Search objects");
}

#[test]
fn left_dock_drag_over_a_resource_field_does_not_consume_a_tab() {
    use super::super::gpu::pointer;
    use crate::app::{resource_picker::ResourceField, windows::Tab};
    use crate::resource_ops::{Binding, Library};
    use std::cell::Cell;
    let ctx = egui::Context::default();
    let action = Cell::new(None);
    let field = ResourceField {
        selected: true,
        original: false,
        slot: Binding::Script(None),
        library: &Library::default(),
        action: &action,
        reveal: None,
    };
    let pos = egui::pos2(33., 20.);
    for release in [false, true] {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400., 200.),
            )),
            events: if release {
                vec![egui::Event::PointerMoved(pos), pointer(pos, false)]
            } else {
                vec![egui::Event::PointerMoved(pos)]
            },
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            if release {
                egui::DragAndDrop::set_payload(ctx, Tab::Scenes);
            }
            egui::CentralPanel::default().show(ctx, |ui| field.draw(ui, ""));
            if release {
                assert!(
                    egui::DragAndDrop::has_payload_of_type::<Tab>(ctx),
                    "资源位吞掉了拖动中的工具页"
                );
            }
        });
    }
    assert!(action.take().is_none());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn left_dock_at_three_widths() {
    use super::super::{
        game::pixels,
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dawn = root.parent().unwrap().join("Dawnline");
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |stage: &str| out.join(format!("{stage}-{width}.png"));
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let config = Scratch::new();
        let layout = config.0.join("layout.json");
        let open = || {
            let mut app =
                EditorApp::new(EditorState::load(&dawn, false).unwrap(), Default::default());
            app.enable_layouts(layout.clone());
            app
        };
        let mut app = open();
        let before = app.state.world().world_data();
        let id = app.state.entities()[0].id;
        app.state.select(Some(id));
        for label in [
            "Preferences",
            "Scenes",
            "Window",
            "Project Settings",
            "Scene List",
        ] {
            press(width, &mut frame, &mut app, label, None);
        }
        let origin = text(&frame(&mut app, vec![], None).0, "Scene List");
        let dest = egui::pos2(20., height as f32 * 0.4);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(origin), pointer(origin, true)],
            None,
        );
        for i in 1..=6 {
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(
                    origin + (dest - origin) * (i as f32 / 6.),
                )],
                None,
            );
        }
        frame(&mut app, vec![], Some(&shot("left-target")));
        frame(&mut app, vec![pointer(dest, false)], None);
        frame(&mut app, vec![], None);
        let (left, scene) = frame(&mut app, vec![], Some(&shot("left-tool")));
        assert!(text(&left, "Scene List").y < 130.);
        text(&left, "Show Hierarchy");
        // 先量真实分隔线再拖，验证左侧、右侧尺寸各自保存。
        let edge = egui::pos2(scene.left(), scene.center().y);
        let end = edge - egui::vec2(30., 0.);
        frame(&mut app, vec![egui::Event::PointerMoved(edge)], None);
        frame(&mut app, vec![pointer(edge, true)], None);
        frame(&mut app, vec![egui::Event::PointerMoved(end)], None);
        frame(&mut app, vec![pointer(end, false)], None);
        let (_, resized) = frame(&mut app, vec![], Some(&shot("left-resized")));
        assert!(
            (scene.left() - resized.left() - 30.).abs() < 1.,
            "{width} {scene:?} {resized:?}"
        );
        press(width, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (three, area) = frame(&mut app, vec![], Some(&shot("three")));
        assert!(text(&three, "Project Settings").x > width as f32 * 0.5);
        assert!(text(&three, "Scene List").x < area.left());
        assert!(text(&three, "Editor Preferences").y > area.bottom());
        assert!(area.width() >= 335., "{area:?}");
        for label in [
            "Show Hierarchy",
            "Show Inspector",
            "Project name",
            "Build order",
            "Language",
            "View",
        ] {
            text(&three, label);
        }
        for name in ["Window", "Save Layout"] {
            press(width, &mut frame, &mut app, name, None);
        }
        frame(&mut app, vec![], None);
        fs::copy(&layout, out.join(format!("three-{width}.json"))).unwrap();
        assert_eq!(app.state.selected(), Some(id));
        assert_eq!(app.state.world().world_data(), before);
        drop(app);
        drop(frame);
        let mut frame = frames_at(width, height, || now);
        let mut app = open();
        for _ in 0..3 {
            frame(&mut app, vec![], None);
        }
        let (loaded, restored) = frame(&mut app, vec![], Some(&shot("three-loaded")));
        assert_eq!(restored, area);
        text(&loaded, "Build order");
        text(&loaded, "Language");
        text(&loaded, "Project name");
        for name in ["Window", "Game", "Play", "Pause", "Step"] {
            press(width, &mut frame, &mut app, name, None);
        }
        let (paused, _) = frame(&mut app, vec![], Some(&shot("three-paused")));
        text(&paused, "Step 1");
        let image = pixels(&app);
        press(width, &mut frame, &mut app, "Show Hierarchy", None);
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("tree-back"))).0;
        text(&screen, "Search objects");
        assert_eq!(app.state.play_log.step, 1);
        assert!(image == pixels(&app));
        assert!(!app.game.focused);
        press(width, &mut frame, &mut app, "Stop", None);
        frame(&mut app, vec![], None);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}
