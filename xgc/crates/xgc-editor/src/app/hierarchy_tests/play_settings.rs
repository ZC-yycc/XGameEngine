//! 预览偏好草稿仅在应用后生效，切页、关闭和停止请求都不能悄悄丢掉修改。
use super::{
    egui, key, play_diagnostics::editor, text, unsaved::click, unsaved::request_close, visible_text,
};

#[test]
fn play_settings_dock_retains_draft_and_guards_stop() {
    let (_tmp, mut ui) = editor("function update(ctx) end");
    click(&mut ui, "Play");
    click(&mut ui, "Game Settings");
    text(&ui.frame(vec![]), "Play preview only");
    click(&mut ui, "Русский");
    click(&mut ui, "High");
    click(&mut ui, "Close");
    let out = request_close(&mut ui);
    assert!(out.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::CancelClose));
    click(&mut ui, "Close");
    click(&mut ui, "Stop");
    assert!(ui.app.state.is_playing());
    text(&ui.frame(vec![]), "Play preview only");
    click(&mut ui, "Cancel");
    click(&mut ui, "Stop");
    assert!(!ui.app.state.is_playing());
}

#[test]
fn play_settings_shared_alternate_keys_and_retry() {
    use xgc_sim::{Binding::Key, InputMap, KeyCode};
    let (tmp, mut ui) = editor("function update(ctx) end");
    click(&mut ui, "Play");
    let state = &mut ui.app.state;
    let profile = xgc_store::UserData::at(
        &tmp.0,
        xgc_store::DataScope::Preview,
        &state.project.as_ref().unwrap().manifest().game_id,
    );
    let root = profile.root().unwrap();
    let play = state.play.as_mut().unwrap();
    play.runner.set_user_data(profile);
    let mut authored = InputMap::default();
    authored
        .actions
        .insert("Interact".into(), vec![Key(KeyCode::KeyE)]);
    authored
        .actions
        .insert("Jump".into(), vec![Key(KeyCode::Space), Key(KeyCode::KeyJ)]);
    play.input = Some(authored.clone());
    play.settings = xgc_host::window::SettingsMenu::new(&play.runner, &mut play.input);
    for label in ["Game Settings", "English", "High", "Keyboard", "E"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Press a key");
    ui.frame(vec![key(egui::Key::J)]);
    let mut release = key(egui::Key::J);
    if let egui::Event::Key { pressed, .. } = &mut release {
        *pressed = false;
    }
    let release_again = release.clone();
    ui.frame(vec![release]);
    let shared = "J   Interact / Jump";
    text(&ui.frame(vec![]), shared);
    click(&mut ui, "Reset keys");
    assert!(visible_text(&ui.frame(vec![]), shared).is_none());
    click(&mut ui, "E");
    let mut stop = key(egui::Key::P);
    let shortcut = egui::Modifiers::COMMAND;
    if let egui::Event::Key { modifiers, .. } = &mut stop {
        *modifiers = shortcut;
    }
    ui.input(egui::RawInput {
        events: vec![stop],
        modifiers: shortcut,
        ..Default::default()
    });
    assert!(ui.app.state.is_playing());
    text(&ui.frame(vec![]), "Press a key");
    ui.frame(vec![key(egui::Key::Escape)]);
    text(&ui.frame(vec![]), "E");
    click(&mut ui, "E");
    text(&ui.frame(vec![]), "Press a key");
    ui.frame(vec![key(egui::Key::J)]);
    click(&mut ui, "Revert");
    assert!(visible_text(&ui.frame(vec![]), shared).is_none());
    click(&mut ui, "E");
    click(&mut ui, "Close");
    ui.frame(vec![key(egui::Key::K)]);
    click(&mut ui, "Game Settings");
    click(&mut ui, "E");
    ui.frame(vec![release_again]);
    ui.frame(vec![key(egui::Key::J)]);
    click(&mut ui, "Dock Bottom");
    click(&mut ui, "Maximize");
    text(&ui.frame(vec![]), shared);
    click(&mut ui, "Restore");
    click(&mut ui, "Dock Right");
    std::fs::create_dir_all(root.parent().unwrap()).unwrap();
    std::fs::write(&root, b"blocked").unwrap();
    click(&mut ui, "Apply Preview");
    text(
        &ui.frame(vec![]),
        "Could not save. Check access to your user folder.",
    );
    let play = ui.app.state.play.as_ref().unwrap();
    assert_eq!(play.runner.preferences(), &Default::default());
    assert_eq!(
        xgc_host::binding_labels(play.input.as_ref().unwrap())["Interact"],
        "E"
    );
    std::fs::remove_file(&root).unwrap();
    click(&mut ui, "Apply Preview");
    let play = ui.app.state.play.as_ref().unwrap();
    assert_eq!(
        play.runner.preferences().language,
        xgc_host::Language::English
    );
    assert_eq!(
        play.runner.preferences().quality,
        Some(xgc_render::QualityPreset::High)
    );
    assert_eq!(play.runner.game_text().bindings["Interact"], "J");
    assert_eq!(
        xgc_host::binding_labels(play.input.as_ref().unwrap())["Interact"],
        "J"
    );
    assert_eq!(xgc_host::binding_labels(&authored)["Interact"], "E");
    let path = root.join("settings.json");
    let bytes = std::fs::read(&path).unwrap();
    for label in ["Game Settings", "Reset all", "Cancel", "Stop"] {
        click(&mut ui, label);
    }
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert!(!ui.app.state.is_playing());
}
#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn play_settings_preview_at_three_widths() {
    use super::{
        gpu::{frames_at, press},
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
        for label in [
            "Window",
            "Game",
            "Play",
            "Pause",
            "Game Settings",
            "Русский",
            "High",
        ] {
            press(width, &mut frame, &mut app, label, None);
        }
        press(
            width,
            &mut frame,
            &mut app,
            "Keyboard",
            Some(&shot("general")),
        );
        press(width, &mut frame, &mut app, "E", Some(&shot("keys")));
        frame(&mut app, vec![key(egui::Key::D)], None);
        let (out, _) = frame(&mut app, vec![], Some(&shot("shared")));
        text(&out, "D   Interact / Horizontal movement  +");
        press(width, &mut frame, &mut app, "Dock Bottom", None);
        frame(&mut app, vec![], Some(&shot("bottom")));
        for label in ["Step", "Stop", "Cancel", "Stop"] {
            press(width, &mut frame, &mut app, label, None);
        }
        assert!(!app.state.is_playing());
        assert_eq!(app.state.world().world_data(), before);
    }
}

#[test]
#[ignore = "在 GPU 上逐页检查播放器六语排版，使用 XGC_WINDOWS_OUTPUT"]
fn play_settings_player_languages() {
    use super::{egui_wgpu, gpu::pointer, wgpu, EditorState, GpuContext};
    use std::path::PathBuf;
    use xgc_host::Language;

    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../acceptance/real-project/LanternHarbor-xgc");
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let mut state = EditorState::load(&project, false).unwrap();
    state.play(Default::default()).unwrap();
    let play = state.play.as_mut().unwrap();
    let ctx = egui::Context::default();
    xgc_host::window::install_fonts(&ctx);
    let gpu = GpuContext::headless().unwrap();
    let mut painter = egui_wgpu::Renderer::new(
        gpu.device(),
        wgpu::TextureFormat::Rgba8Unorm,
        None,
        1,
        false,
    );
    for (lang, keyboard, cancel) in [
        (Language::ALL[0], "键盘绑定", "取消"),
        (Language::ALL[1], "鍵盤綁定", "取消"),
        (Language::ALL[2], "Keyboard", "Cancel"),
        (Language::ALL[3], "キー設定", "キャンセル"),
        (Language::ALL[4], "키 설정", "취소"),
        (Language::ALL[5], "Клавиши", "Отмена"),
    ] {
        play.settings.open(&mut play.runner);
        let mut frame = |events: Vec<egui::Event>, shot: Option<&str>| {
            let mut out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    play.settings.show(ctx, &mut play.runner, &mut play.input);
                },
            );
            for (id, delta) in out.textures_delta.set.drain(..) {
                painter.update_texture(gpu.device(), gpu.queue(), id, &delta);
            }
            if let Some(tag) = shot {
                let path = dir.join(format!("player-{tag}-{}.png", lang.code()));
                super::super::write_ui_shot(
                    &gpu,
                    &ctx,
                    &mut painter,
                    out.clone(),
                    [1280, 720],
                    &path,
                )
                .unwrap();
            }
            out
        };
        for (label, shot) in [
            (lang.native_name(), None),
            (keyboard, Some("general")),
            (cancel, Some("keys")),
        ] {
            frame(vec![], None);
            frame(vec![], None);
            let out = frame(vec![], shot);
            let pos = text(&out, label);
            if shot.is_some() {
                text(&out, xgc_host::window::settings_title(lang));
                if shot == Some("keys") {
                    text(&out, "E");
                    text(&out, "W");
                }
            }
            frame(vec![egui::Event::PointerMoved(pos)], None);
            frame(vec![pointer(pos, true)], None);
            frame(vec![pointer(pos, false)], None);
        }
        assert!(!play.settings.is_open());
    }
}
