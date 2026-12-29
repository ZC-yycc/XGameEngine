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
    ProjectSession::create(root, "main", &world).unwrap();
    let path = root.join("project.xgc");
    let mut manifest = load_project(&path).unwrap();
    manifest.input = Some("input.ron".into());
    manifest.quality.msaa = Some(4);
    fs::write(root.join("input.ron"),r#"InputMap(actions:{"Jump":[Key(Space)]},axes:{"Move":(positive:[Key(KeyD)],negative:[Key(KeyA)])})"#).unwrap();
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

#[test]
fn failed_checkpoint_stops_catch_up_until_player_decides() {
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
