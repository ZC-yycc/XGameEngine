//! 通过子进程隔离环境变量。读取真实工程，检查实际的输入、输出 PCM 和渲染参数。
use super::*;
use std::{env, fs, path::Path, process::Command};
use xgc_store::{load_project, save_project, ProjectSession};
use xgc_world::{Script, Transform, World};

fn fixture(root: &Path) -> String {
    fs::create_dir_all(root).unwrap();
    let mut world = World::new();
    world.spawn((
        Transform::default(),
        Script {
            paths: vec!["Scripts/game.lua".into()],
        },
    ));
    ProjectSession::create(root, "main", &world, &[]).unwrap();
    let path = root.join("project.xgc");
    let mut manifest = load_project(&path).unwrap();
    manifest.quality.msaa = Some(4);
    fs::write(
        root.join("Scripts/game.lua"),
        r#"function update(ctx)
        set_master_volume(ctx,0.5)
        play_sound(ctx,"Resources/click.wav",1,1)
        if action_pressed(ctx,"Jump") then set_pos(ctx,7,current_language(ctx)=="ru" and 9 or 0,0) end
    end"#,
    )
    .unwrap();
    xgc_sim::write_wav_mono(
        &root.join("Resources/click.wav"),
        xgc_host::AUDIO_SAMPLE_RATE,
        &[0.5; 1600],
    )
    .unwrap();
    save_project(&path, &manifest).unwrap();
    manifest.game_id.to_string()
}

fn launch(path: &Path) -> PlayerApp {
    let app = PlayerApp::new(
        Launch::new(path, None, None).unwrap(),
        Default::default(),
        None,
    );
    assert!(app.error.is_none(), "{:?}", app.error);
    app
}

fn sample(app: &mut PlayerApp, key: egui::Key) -> (f32, f32) {
    app.input.replay_key(key, true);
    let runner = app.runner.as_mut().unwrap();
    runner
        .step_window(app.input_map.as_ref(), &mut app.input)
        .unwrap();
    let world = runner.world();
    let key = world.entity_keys().next().unwrap().1;
    (
        world.get::<Transform>(key).unwrap().position[0],
        runner.audio_samples()[0],
    )
}

fn blocked_checkpoint() -> (PlayerApp, PathBuf, PathBuf) {
    let temp = env::temp_dir().join(format!(
        "xgc-save-prompt-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let root = temp.join("Game");
    let id = fixture(&root);
    fs::write(
        root.join("Scripts/game.lua"),
        r#"function start(ctx)
        set_pos(ctx, 3, 4, 5)
        save_game(ctx, "level")
    end"#,
    )
    .unwrap();
    let data = xgc_store::UserData::at(&temp, xgc_store::DataScope::Player, &id.parse().unwrap());
    let profile = data.root().unwrap();
    fs::create_dir_all(&profile).unwrap();
    // 只占用本次测试的 Saves 路径，模拟受限目录，不改变用户权限。
    let blocker = profile.join("Saves");
    fs::write(&blocker, b"stop").unwrap();
    let mut app = launch(&root);
    app.runner.as_mut().unwrap().set_user_data(data);
    app.diagnostics = false;
    (app, temp, profile)
}

#[test]
fn failed_checkpoint_stops_catch_up_until_player_decides() {
    let (mut app, temp, profile) = blocked_checkpoint();
    let blocker = profile.join("Saves");
    app.tick(Duration::from_millis(120));
    assert!(!app.failed, "{:?}", app.error);
    assert_eq!(fs::read(&blocker).unwrap(), b"stop");
    assert_eq!(app.frames, 1, "保存失败后仍在追帧，玩家没有机会重试");
    app.tick(Duration::from_secs(1));
    assert_eq!(app.frames, 1);
    assert!(app.awaiting_save_choice());
    assert!(app.saved_at.is_none());
    app.resolve_save(window::SaveChoice::Retry);
    assert!(app.awaiting_save_choice() && app.retry_failed);
    assert_eq!(fs::read(&blocker).unwrap(), b"stop");
    fs::remove_file(&blocker).unwrap();
    app.resolve_save(window::SaveChoice::Retry);
    assert!(!app.awaiting_save_choice() && app.saved_at.is_some());
    let saved = xgc_store::read_save(&profile, "level").unwrap();
    assert_eq!(saved.entities[0].position, [3., 4., 5.]);
    assert_eq!(app.frames, 1);
    app.tick(Duration::from_millis(20));
    assert_eq!(app.frames, 2);
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn close_keeps_failed_checkpoint_until_an_explicit_quit_choice() {
    use egui::{Event, ViewportCommand, ViewportEvent, ViewportId};

    for save in [true, false] {
        let (mut app, temp, profile) = blocked_checkpoint();
        let ctx = egui::Context::default();
        let frame = |app: &mut PlayerApp, closing: bool, events| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 720.),
                )),
                events,
                ..Default::default()
            };
            if closing {
                input
                    .viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .events
                    .push(ViewportEvent::Close);
            }
            ctx.run(input, |ctx| {
                app.save_prompt(ctx, xgc_host::Language::English)
            })
        };
        let command = |output: &egui::FullOutput, cmd| {
            output.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&cmd)
        };
        let click = |app: &mut PlayerApp, label: &str| {
            frame(app, false, vec![]);
            let output = frame(app, false, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    egui::Shape::Text(s) if s.galley.text() == label => {
                        let point = s.pos + s.galley.size() * 0.5;
                        item.clip_rect.contains(point).then_some(point)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("未显示按钮 {label}"));
            let button = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(app, false, vec![Event::PointerMoved(pos), button(true)]);
            let result = frame(app, false, vec![button(false)]);
            command(&result, ViewportCommand::Close)
        };
        assert!(!command(
            &frame(&mut app, true, vec![]),
            ViewportCommand::CancelClose
        ));
        app.tick(Duration::from_millis(120));
        for _ in 0..2 {
            let response = frame(&mut app, true, vec![]);
            assert!(command(&response, ViewportCommand::CancelClose));
            assert!(!command(&response, ViewportCommand::Close));
        }
        assert!(!click(&mut app, "Save and quit"));
        assert!(app.retry_failed && app.awaiting_save_choice());
        assert!(!click(&mut app, "Cancel quitting"));
        assert!(!app.quit_after_save && app.awaiting_save_choice());
        assert!(!click(&mut app, "Retry save"));
        assert!(command(
            &frame(&mut app, true, vec![]),
            ViewportCommand::CancelClose
        ));
        fs::remove_file(profile.join("Saves")).unwrap();
        // 解除占用后也不能自行保存或退出。
        assert!(!command(
            &frame(&mut app, false, vec![]),
            ViewportCommand::Close
        ));
        assert!(app.awaiting_save_choice());
        if save {
            assert!(click(&mut app, "Save and quit"));
            let snapshot = xgc_store::read_save(&profile, "level").unwrap();
            assert_eq!(snapshot.entities[0].position, [3., 4., 5.]);
        } else {
            assert!(click(&mut app, "Quit without saving"));
            assert!(!profile.join("Saves").exists());
        }
        assert_eq!(app.frames, 1);
        assert!(!app.awaiting_save_choice());
        fs::remove_dir_all(temp).unwrap();
    }
}

#[test]
fn persisted_settings_change_the_first_frame() {
    let Some(temp) = env::var_os("XGC_FIRST_SETTINGS_CHILD") else {
        let temp = env::temp_dir().join(format!(
            "xgc-pref-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&temp).unwrap();
        let output = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "window::settings_tests::persisted_settings_change_the_first_frame",
                "--nocapture",
            ])
            .env("LOCALAPPDATA", &temp)
            .env("XDG_DATA_HOME", &temp)
            .env("HOME", &temp)
            .env("XGC_FIRST_SETTINGS_CHILD", &temp)
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        fs::remove_dir_all(temp).unwrap();
        return;
    };
    let temp = PathBuf::from(temp);
    let root = temp.join("Game");
    let id = fixture(&root);
    let defaults = fs::read(root.join("input.ron")).unwrap();
    let mut plain = launch(&root);
    assert!(!temp.join("XGC").exists());
    let (position, original) = sample(&mut plain, egui::Key::Space);
    assert_eq!(position, 7.);
    assert!(original > 0.);
    let profile = temp.join("XGC/Player").join(&id);
    fs::create_dir_all(&profile).unwrap();
    let file = profile.join("settings.json");
    fs::write(&file,r#"{"version":1,"language":"ru","volume":25,"quality":"Low","bindings":[{"target":{"Action":"Jump"},"key":"KeyJ"}]}"#).unwrap();
    let mut app = launch(&root);
    assert_eq!(app.render_settings.1.resolve(4).msaa, 1, "没有应用玩家画质");
    let (position, quiet) = sample(&mut app, egui::Key::J);
    assert_eq!(position, 7., "改键没有生效");
    let world = app.runner.as_ref().unwrap().world();
    let key = world.entity_keys().next().unwrap().1;
    assert_eq!(
        world.get::<Transform>(key).unwrap().position[1],
        9.,
        "脚本没有读到俄语"
    );
    assert!(
        (quiet - original * 0.25).abs() < 1e-5,
        "实际混音未按用户音量缩放"
    );
    assert_eq!(sample(&mut launch(&root), egui::Key::Space).0, 0.);
    assert_eq!(fs::read(root.join("input.ron")).unwrap(), defaults);
    assert!(!profile.join("Saves").exists());
    // 实窗回放必须在载入前就确定用途，否则首帧已经用了玩家改键和音量。
    fs::write(temp.join("keys"), "frames 1\n").unwrap();
    let replay = WindowReplay {
        state: Replay::open(&temp.join("keys"), &temp.join("out"), None, vec![]).unwrap(),
        result: Default::default(),
        started: Instant::now(),
        renders: 0,
    };
    fs::write(
        root.join("Scripts/game.lua"),
        r#"function update(ctx)
        assert(current_language(ctx)=="zh-CN")
        if action_pressed(ctx,"Jump") then set_pos(ctx,7,0,0) end
        save_game(ctx,"test")
    end"#,
    )
    .unwrap();
    let mut replay = PlayerApp::new(
        Launch::new(&root, None, None).unwrap(),
        Default::default(),
        Some(replay),
    );
    assert_eq!(replay.render_settings.1.msaa, Some(4));
    assert_eq!(sample(&mut replay, egui::Key::Space).0, 7.);
    assert!(!profile.join("Saves").exists());
    assert!(temp
        .join("XGC/Automation")
        .join(&id)
        .join("Saves/test.sav")
        .is_file());

    let slot = profile.join("Saves/level.sav");
    fs::create_dir_all(slot.parent().unwrap()).unwrap();
    fs::write(&slot, b"progress").unwrap();
    for invalid in [
        "broken",
        r#"{"version":1,"language":"ko","volume":101,"quality":"Low","bindings":[]}"#,
        r#"{"version":1,"language":"xx","volume":75,"quality":null,"bindings":[]}"#,
    ] {
        fs::write(&file, invalid).unwrap();
        let mut damaged = launch(&root);
        let runner = damaged.runner.as_mut().unwrap();
        assert!(runner
            .preferences_error()
            .unwrap()
            .contains("settings.json"));
        assert_eq!(runner.preferences(), &Default::default());
        assert_eq!(fs::read_to_string(&file).unwrap(), invalid);
        runner.save_preferences(Default::default()).unwrap();
        assert!(runner.preferences_error().is_none());
        assert_eq!(fs::read(&slot).unwrap(), b"progress");
    }
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    let mut broken = launch(&root);
    let runner = broken.runner.as_mut().unwrap();
    let mut changed = runner.preferences().clone();
    changed.volume = 0;
    assert!(runner.save_preferences(changed).is_err());
    assert_eq!(runner.preferences().volume, 100);
    assert!(file.is_dir());
    assert_eq!(fs::read(slot).unwrap(), b"progress");
}
