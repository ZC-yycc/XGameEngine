//! 工作区边缘为尚未打开的停靠区提供落点，不能要求预先打开目标页签。
mod left;
mod resize;
use super::{egui, text, unsaved::click, visible_text, EditorState, HierarchyUi};
use crate::app::first_frame_tests::static_project;

fn drag_to(ui: &mut HierarchyUi<'_>, origin: egui::Pos2, end: egui::Pos2, cancel: bool) {
    ui.frame(vec![egui::Event::PointerMoved(origin)]);
    ui.button(origin, true);
    for i in 1..=6 {
        ui.frame(vec![egui::Event::PointerMoved(
            origin + (end - origin) * (i as f32 / 6.),
        )]);
    }
    if cancel {
        ui.frame(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]);
    }
    ui.button(end, false);
    ui.frame(vec![]);
}

#[test]
fn dock_edges_empty_zones_preserve_scene_draft_and_cancel() {
    let project = static_project();
    let file = project.0.join("project.xgc");
    let before = std::fs::read(&file).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    click(&mut ui, "Scenes");
    click(&mut ui, "New scene name (optional)");
    ui.frame(vec![egui::Event::Paste("新场景".into())]);
    let origin = text(&ui.frame(vec![]), "Scene List");
    let right = egui::pos2(1264., 274.);
    drag_to(&mut ui, origin, right, true);
    assert!(text(&ui.frame(vec![]), "Scene List").x < 300.);
    drag_to(&mut ui, origin, right, false);
    let screen = ui.frame(vec![]);
    let moved = text(&screen, "Scene List");
    assert!(moved.x > 660., "拖到右缘应能建立新工具区，实际 {moved:?}");
    text(&screen, "新场景");
    drag_to(&mut ui, moved, egui::pos2(640., 679.), false);
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "Scene List").x < 300.);
    text(&screen, "新场景");
    text(&screen, "Inspector");
    click(&mut ui, "Cancel");
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn dock_edges_drag_home_panel_titles_with_no_target_tab() {
    for title in ["Hierarchy", "Inspector", "Content Browser", "Play Log"] {
        let project = static_project();
        let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1440);
        let id = ui.app.state.entities()[0].id;
        ui.app.state.select(Some(id));
        ui.frame(vec![]);
        let origin = text(&ui.frame(vec![]), title);
        drag_to(&mut ui, origin, egui::pos2(1420., 286.), false);
        let screen = ui.frame(vec![]);
        assert!(
            visible_text(&screen, "Dock Bottom").is_some(),
            "{title} 拖到右边失败"
        );
        assert_eq!(ui.app.state.selected(), Some(id));
        assert!(!ui.app.state.is_dirty());
    }
}

#[test]
#[ignore = "需 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn dock_edges_three_widths_preserve_paused_step_and_return_home() {
    use super::{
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
        let mut app = EditorApp::new(EditorState::load(&dawn, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        for label in ["Window", "Game", "Play", "Pause", "Step"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let step = app.state.play_log.step;
        assert_eq!(step, 1);
        let selected = app.state.selected();
        let w = width as f32;
        let h = height as f32;
        for (dest, target, result) in [
            (egui::pos2(w - 18., h * 0.40), "right-target", "right"),
            (egui::pos2(w * 0.5, h - 44.), "bottom-target", "bottom"),
            (egui::pos2(20., h * 0.5), "home-target", "home"),
        ] {
            let screen = frame(&mut app, vec![], None).0;
            let pos = text(&screen, "Hierarchy");
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(pos), pointer(pos, true)],
                None,
            );
            for i in 1..=6 {
                frame(
                    &mut app,
                    vec![egui::Event::PointerMoved(
                        pos + (dest - pos) * (i as f32 / 6.),
                    )],
                    None,
                );
            }
            frame(&mut app, vec![], Some(&shot(target)));
            frame(&mut app, vec![pointer(dest, false)], None);
            frame(&mut app, vec![], None);
            let settled = frame(&mut app, vec![], Some(&shot(result))).0;
            let actual = text(&settled, "Hierarchy");
            match result {
                "right" => assert!(actual.x > w * 0.48, "{actual:?}"),
                "bottom" => assert!(actual.y > h * 0.40, "{actual:?}"),
                _ => assert!(actual.x < 125. && actual.y < 140., "{actual:?}"),
            }
            assert_eq!(app.state.play_log.step, step);
            assert_eq!(app.state.selected(), selected);
            assert!(!app.game.focused);
        }
        press(width, &mut frame, &mut app, "Stop", None);
        frame(&mut app, vec![], None);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn dock_edges_game_above_and_left_follow_the_dragged_title() {
    let tmp = crate::scratch::Scratch::new();
    let layout = tmp.0.join("layout.json");
    let open = || {
        let mut ui = HierarchyUi::new(super::World::new(), 1440);
        ui.app.enable_layouts(layout.clone());
        ui.frame(vec![]);
        ui
    };
    let mut ui = open();
    click(&mut ui, "Window");
    click(&mut ui, "Game");
    let top = egui::pos2(680., 90.);
    let left = egui::pos2(302., 362.);
    let right = egui::pos2(1050., 362.);
    let bottom = egui::pos2(680., 676.);
    for (title, target, horizontal, game_first) in [
        ("Game", top, false, true),
        ("Game", left, true, true),
        ("Scene", left, true, false),
        ("Scene", right, true, true),
        ("Scene", top, false, false),
        ("Scene", bottom, false, true),
    ] {
        let origin = text(&ui.frame(vec![]), title);
        drag_to(&mut ui, origin, target, false);
        let screen = ui.frame(vec![]);
        let game = text(&screen, "Game");
        let scene = text(&screen, "Scene");
        let axis = usize::from(!horizontal);
        assert!(
            (game[axis] - scene[axis]).abs() > 125.,
            "{title} {target:?} {game:?} {scene:?}"
        );
        assert_eq!(
            game[axis] < scene[axis],
            game_first,
            "{title} {target:?} {game:?} {scene:?}"
        );
        assert!(!ui.app.immersive);
    }
    let origin = text(&ui.frame(vec![]), "Game");
    drag_to(&mut ui, origin, bottom, true);
    for name in ["Window", "Save Layout"] {
        click(&mut ui, name);
    }
    ui.frame(vec![]);
    let mut reopened = open();
    let screen = reopened.frame(vec![]);
    assert!(text(&screen, "Game").y < text(&screen, "Scene").y);
    click(&mut reopened, "Left");
    let side = reopened.frame(vec![]);
    assert!(text(&side, "Game").x < text(&side, "Scene").x);
    reopened.width = 1280;
    let compact = reopened.frame(vec![]);
    text(&compact, "Split");
    reopened.width = 1440;
    let side = reopened.frame(vec![]);
    assert!(text(&side, "Game").x < text(&side, "Scene").x);
    click(&mut reopened, "Above");
    let screen = reopened.frame(vec![]);
    assert!(text(&screen, "Game").y < text(&screen, "Scene").y);
    assert!(!reopened.app.state.is_dirty());
}

#[test]
fn dock_edges_stop_restores_the_original_divider() {
    let (_tmp, mut ui) = super::play_diagnostics::editor("function update(ctx) end");
    for name in ["Window", "Game"] {
        click(&mut ui, name);
    }
    let before = ui.app.game.fraction;
    let line = text(&ui.frame(vec![]), "Game").y - 21.;
    for name in ["Play", "Pause", "Step"] {
        click(&mut ui, name);
    }
    drag_to(
        &mut ui,
        egui::pos2(600., line),
        egui::pos2(600., line - 50.),
        false,
    );
    assert!(ui.app.game.fraction < before);
    click(&mut ui, "Stop");
    let screen = ui.frame(vec![]);
    assert_eq!(ui.app.game.fraction, before);
    assert_eq!(text(&screen, "Game").y - 21., line);
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn view_close_split_and_tabs_keep_paused_game_pixels_and_selection() {
    use super::{
        game::pixels,
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let path = root.parent().unwrap().join("Dawnline");
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |stage: &str| out.join(format!("{stage}-{w}.png"));
        let now = Instant::now();
        let mut frame = frames_at(w, h, || now);
        let mut app = EditorApp::new(EditorState::load(&path, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let id = app.state.entities()[0].id;
        app.state.select(Some(id));
        let camera = app.orbit.view([1280, 720]);
        for item in ["Window", "Game", "Play", "Pause", "Step"] {
            press(w, &mut frame, &mut app, item, None);
        }
        let screen = frame(&mut app, vec![], Some(&shot("split-close"))).0;
        let picture = pixels(&app);
        let selection = app.state.selected();
        let close = text(&screen, "Scene") + egui::vec2(42., 0.);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(close), pointer(close, true)],
            None,
        );
        frame(&mut app, vec![pointer(close, false)], None);
        frame(&mut app, vec![], None);
        let only = frame(&mut app, vec![], Some(&shot("game-only"))).0;
        text(&only, "Game");
        assert!(visible_text(&only, "Scene").is_none());
        assert!(!app.game.scene_visible && !app.game.focused);
        assert!(picture == pixels(&app));
        assert_eq!(app.state.play_log.step, 1);
        for item in ["Window", "Scene"] {
            press(w, &mut frame, &mut app, item, None);
        }
        frame(&mut app, vec![], None);
        let tabs = frame(&mut app, vec![], Some(&shot("scene-back"))).0;
        text(&tabs, "Scene");
        assert!(app.game.scene_visible && app.game.picture.is_none());
        let close = text(&tabs, "Game") + egui::vec2(42., 0.);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(close), pointer(close, true)],
            None,
        );
        frame(&mut app, vec![pointer(close, false)], None);
        let single = frame(&mut app, vec![], Some(&shot("scene-only"))).0;
        assert!(visible_text(&single, "Game").is_none());
        assert!(!app.game.focused && app.game.image.is_none());
        for item in ["Window", "Game"] {
            press(w, &mut frame, &mut app, item, None);
        }
        frame(&mut app, vec![], Some(&shot("both-back")));
        assert!(app.game.scene_visible && !app.game.focused);
        assert!(picture == pixels(&app));
        assert_eq!(app.state.selected(), selection);
        assert_eq!(app.state.play_log.step, 1);
        press(w, &mut frame, &mut app, "Stop", None);
        frame(&mut app, vec![], None);
        assert_eq!(app.state.selected(), Some(id));
        assert_eq!(app.orbit.view([1280, 720]), camera);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn view_close_scene_tab_keeps_game_and_round_trips_layout() {
    let home = crate::scratch::Scratch::new();
    let path = home.0.join("layout.json");
    let open = || {
        let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
        ui.app.enable_layouts(path.clone());
        ui.frame(vec![]);
        ui
    };
    let mut ui = open();
    let before = ui.app.state.world().world_data();
    for item in ["Window", "Game", "Tabs", "Scene"] {
        click(&mut ui, item);
    }
    let scene = text(&ui.frame(vec![]), "Scene");
    ui.click(scene + egui::vec2(42., 0.));
    let only = ui.frame(vec![]);
    text(&only, "Game");
    assert!(
        visible_text(&only, "Scene").is_none(),
        "关闭 Scene 后应该只留下 Game"
    );
    assert!(!ui.app.game.scene_visible && ui.app.game.image.is_some());
    click(&mut ui, "Window");
    click(&mut ui, "Save Layout");
    ui.frame(vec![]);
    assert_eq!(before, ui.app.state.world().world_data());
    let mut ui = open();
    let screen = ui.frame(vec![]);
    text(&screen, "Game");
    assert!(visible_text(&screen, "Scene").is_none());
    click(&mut ui, "Window");
    click(&mut ui, "Scene");
    let screen = ui.frame(vec![]);
    text(&screen, "Scene");
    let game = text(&screen, "Game");
    ui.click(game + egui::vec2(42., 0.));
    let screen = ui.frame(vec![]);
    text(&screen, "Perspective");
    assert!(visible_text(&screen, "Game").is_none());
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn dock_edges_game_drag_tabs_side_and_vertical_split() {
    use crate::app::game::Dock;
    let mut ui = HierarchyUi::new(super::World::new(), 1440);
    click(&mut ui, "Window");
    click(&mut ui, "Game");
    ui.frame(vec![]);
    let game = text(&ui.frame(vec![]), "Game");
    drag_to(&mut ui, game, egui::pos2(680., 376.), false);
    assert!(
        ui.app.game.dock == Dock::Tabs,
        "Game 拖向视口中央应合并为页签"
    );
    assert!(!ui.app.immersive);
    let tab = text(&ui.frame(vec![]), "Game");
    drag_to(&mut ui, tab, egui::pos2(1050., 356.), false);
    assert!(ui.app.game.dock == Dock::Right, "Game 拖向视口右缘应并排");
    assert!(ui.app.game.scene_visible);
    let side = text(&ui.frame(vec![]), "Game");
    drag_to(&mut ui, side, egui::pos2(681., 674.), true);
    assert!(ui.app.game.dock == Dock::Right);
    drag_to(&mut ui, side, egui::pos2(681., 674.), false);
    assert!(ui.app.game.dock == Dock::Bottom, "Game 拖向下缘应上下分屏");
    assert!(ui.app.game.scene_visible);
    assert!(!ui.app.state.is_dirty());
}

#[test]
#[ignore = "需 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn dock_edges_game_pixels_and_focus_after_dragging_titles() {
    use super::{
        game::pixels,
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use crate::app::game::Dock;
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dawn = root.parent().unwrap().join("Dawnline");
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |stage: &str| out.join(format!("{stage}-{width}.png"));
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let mut app = EditorApp::new(EditorState::load(&dawn, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let config = crate::scratch::Scratch::new();
        let layout = config.0.join("layout.json");
        app.enable_layouts(layout.clone());
        for label in ["Window", "Game"] {
            press(width, &mut frame, &mut app, label, None);
        }
        // 比较进入与离开 Play 的编辑态矩形，试玩时的视口工具栏高度不同。
        let (_, initial) = frame(&mut app, vec![], None);
        for label in ["Play", "Pause", "Step"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (_, scene) = frame(&mut app, vec![], None);
        let step = app.state.play_log.step;
        let picture = pixels(&app);
        let center = scene.center_bottom() + egui::vec2(0., 3.);
        let right = egui::pos2(scene.right() - 18., center.y);
        for (title, dest, dock, stage) in [
            ("Game", center, Dock::Tabs, "joined"),
            (
                "Game",
                right,
                if width == 1280 {
                    Dock::Tabs
                } else {
                    Dock::Right
                },
                "side",
            ),
            (
                if width <= 1440 { "Scene" } else { "Game" },
                if width <= 1440 {
                    egui::pos2(center.x, 92.)
                } else {
                    egui::pos2(center.x, center.y * 2. - 96.)
                },
                Dock::Bottom,
                "below",
            ),
            ("Game", egui::pos2(center.x, 92.), Dock::Top, "above"),
            (
                "Game",
                egui::pos2(scene.left() + 18., center.y),
                if width == 1280 { Dock::Top } else { Dock::Left },
                "left",
            ),
        ] {
            frame(&mut app, vec![], None);
            let pos = text(&frame(&mut app, vec![], None).0, title);
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(pos), pointer(pos, true)],
                None,
            );
            for i in 1..=6 {
                frame(
                    &mut app,
                    vec![egui::Event::PointerMoved(
                        pos + (dest - pos) * (i as f32 / 6.),
                    )],
                    None,
                );
            }
            let screen = frame(&mut app, vec![], Some(&shot(&format!("to-{stage}")))).0;
            if width == 1280 && stage == "side" {
                assert!(visible_text(&screen, "Game Right").is_none());
                assert!(visible_text(&screen, "Game Left").is_none());
            }
            if stage == "above" {
                text(&screen, "Game Above");
            } else if stage == "left" {
                assert_eq!(visible_text(&screen, "Game Left").is_some(), width != 1280);
            }
            // 上沿放下后在同帧经过 Join Tabs，不能将暂停画面错误合并。
            let mut release = vec![pointer(dest, false)];
            if stage == "above" {
                release.push(egui::Event::PointerMoved(center));
            }
            frame(&mut app, release, None);
            frame(&mut app, vec![], None);
            let result = frame(&mut app, vec![], Some(&shot(stage))).0;
            let scene_title = text(&result, "Scene");
            let game_title = text(&result, "Game");
            if dock != Dock::Tabs {
                let view = text(&result, "View");
                assert!(
                    view.x
                        < if dock == Dock::Right {
                            center.x
                        } else {
                            right.x
                        }
                );
            }
            let image = app.game.visible_image().unwrap();
            if dock == Dock::Top {
                assert!(game_title.y < scene_title.y && image.bottom() <= scene_title.y);
            } else if dock == Dock::Left {
                assert!(game_title.x < scene_title.x && image.right() <= scene_title.x);
            }
            assert!(app.game.dock == dock, "{width} {stage} {dest:?}");
            assert_eq!(app.state.play_log.step, step);
            assert!(!app.game.focused && !app.immersive);
            assert!(
                pixels(&app) == picture,
                "{width} {stage} 拖动改变了 Game 纹理"
            );
        }
        // 每轮使用空白个人目录，留下实际鼠标保存的布局供独立实窗复验。
        for label in ["Window", "Save Layout"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        std::fs::copy(layout, out.join(format!("order-{width}.json"))).unwrap();
        let inside = app.game.visible_image().unwrap().center();
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(inside), pointer(inside, true)],
            None,
        );
        frame(&mut app, vec![pointer(inside, false)], None);
        assert!(app.game.focused);
        assert_eq!(app.state.play_log.step, step);
        press(width, &mut frame, &mut app, "Stop", None);
        let (_, returned) = frame(&mut app, vec![], Some(&shot("stop-order")));
        assert_eq!(returned, initial);
        assert!(!app.game.focused && app.game.dock == Dock::Bottom);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}
