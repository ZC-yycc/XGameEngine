//! 编辑器控制试玩时钟，玩家设置入口属于游戏。两者不能互相接管键盘或阻拦停止。
use super::{egui, play_diagnostics::editor, text, unsaved::click, visible_text};

fn no_player_menu(out: &egui::FullOutput) {
    for label in ["Game Settings", "Apply Preview", "Play preview only"] {
        assert!(
            visible_text(out, label).is_none(),
            "玩家设置出现在编辑器中 {label}"
        );
    }
}

#[test]
fn preview_boundary_toolbar_and_stop() {
    let (_tmp, mut ui) = editor("function update(ctx) set_pos(ctx,3,0,0) end");
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Play");
    no_player_menu(&ui.frame(vec![]));
    click(&mut ui, "Pause");
    click(&mut ui, "Step");
    no_player_menu(&ui.frame(vec![]));
    click(&mut ui, "Stop");
    assert!(!ui.app.state.is_playing());
    assert_eq!(ui.app.state.world().world_data(), before);
    click(&mut ui, "Preferences");
    text(&ui.frame(vec![]), "English");
}

#[test]
fn preview_boundary_window_menu() {
    let (_tmp, mut ui) = editor("function update(ctx) end");
    click(&mut ui, "Play");
    click(&mut ui, "Window");
    let out = ui.frame(vec![]);
    text(&out, "Project Settings");
    text(&out, "Editor Preferences");
    no_player_menu(&out);
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn preview_boundary_game_and_menu_at_three_widths() {
    use super::{
        gpu::{frames_at, pointer, press},
        EditorApp, EditorState,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let project = root.parent().unwrap().join("Dawnline");
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| dir.join(format!("{tag}-{width}.png"));
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let mut app = EditorApp::new(
            EditorState::load(&project, false).unwrap(),
            Default::default(),
        );
        let before = app.state.world().world_data();
        for label in ["Window", "Game", "Play", "Pause", "Step"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (out, area) = frame(&mut app, vec![], Some(&shot("play")));
        no_player_menu(&out);
        assert_eq!(app.state.play_log.step, 1);
        // 在实际暂停画面拖分隔线，调整布局不能在游戏内补发鼠标输入或多执行一步。
        let center = area.center_bottom() + egui::vec2(0., 3.);
        let end = center - egui::vec2(0., 80.);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(center)],
            Some(&shot("divider")),
        );
        frame(&mut app, vec![pointer(center, true)], None);
        frame(&mut app, vec![egui::Event::PointerMoved(end)], None);
        frame(&mut app, vec![pointer(end, false)], None);
        let (_, smaller) = frame(&mut app, vec![], Some(&shot("resized")));
        eprintln!("width={width} before={area:?} after={smaller:?}");
        assert_eq!(area.bottom() - smaller.bottom(), 80.);
        for _ in 0..2 {
            frame(&mut app, vec![pointer(end, true)], None);
            frame(&mut app, vec![pointer(end, false)], None);
        }
        let (_, restored) = frame(&mut app, vec![], None);
        assert_eq!(restored, area);
        assert_eq!(app.game.fraction, 0.5);
        if area.width() >= 780. {
            press(width, &mut frame, &mut app, "Right", None);
            frame(&mut app, vec![], Some(&shot("side")));
            press(width, &mut frame, &mut app, "Below", None);
        }
        assert_eq!(app.state.play_log.step, 1);
        press(width, &mut frame, &mut app, "Window", None);
        frame(&mut app, vec![], None);
        let (out, _) = frame(&mut app, vec![], Some(&shot("window")));
        text(&out, "Project Settings");
        no_player_menu(&out);
        press(width, &mut frame, &mut app, "Game", None);
        press(width, &mut frame, &mut app, "Stop", None);
        let (out, _) = frame(&mut app, vec![], Some(&shot("stop")));
        no_player_menu(&out);
        assert!(!app.state.is_playing());
        assert_eq!(app.state.world().world_data(), before);
    }
}
