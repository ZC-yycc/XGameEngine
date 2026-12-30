//! 通过子进程隔离环境变量。读取真实工程，检查实际的输入、输出 PCM 和渲染参数。
use super::*;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
use xgc_store::{load_project, save_project, ProjectSession};
use xgc_world::{Script, Transform, World};

mod controller;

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

fn sample(app: &mut PlayerApp, key: xgc_sim::KeyCode) -> (f32, f32) {
    app.input.key(key, true);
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
    // 破晓航线的 1280 像素实窗里，左上角目标面板到 x=338，保存反馈需与它分开。
    for [width, height] in [[1280, 720], [1440, 900], [1920, 1080]] {
        let ui = app.overlay([width, height]);
        let mut labels = 0;
        ui.world.for_each::<xgc_world::UiElement>(|_, item| {
            if !item.text.is_empty() {
                labels += 1;
                assert!(item.offset_min[0] >= 354., "保存提示盖住了关卡目标");
                assert_eq!(item.text_align, "center");
                assert!((item.offset_min[0] + item.offset_max[0] - width as f32).abs() < 0.01);
            }
        });
        assert_eq!(labels, 1);
    }
    let saved = xgc_store::read_save(&profile, "level").unwrap();
    assert_eq!(saved.entities[0].position, [3., 4., 5.]);
    assert_eq!(app.frames, 1);
    app.tick(Duration::from_millis(20));
    assert_eq!(app.frames, 2);
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn close_keeps_failed_checkpoint_until_an_explicit_quit_choice() {
    for save in [true, false] {
        let (mut app, temp, profile) = blocked_checkpoint();
        let mut prefs = app.runner.as_ref().unwrap().preferences().clone();
        prefs.language = xgc_host::Language::English;
        app.runner
            .as_mut()
            .unwrap()
            .save_preferences(prefs)
            .unwrap();
        assert!(app.can_close());
        app.tick(Duration::from_millis(120));
        let click = |app: &mut PlayerApp, label: &str| {
            let layout = app.overlay([1280, 720]);
            let pos = layout.center(label);
            app.overlay_click(&layout, pos, true);
            app.overlay_click(&layout, pos, false);
            app.should_exit()
        };
        for _ in 0..2 {
            assert!(!app.can_close());
            assert!(!app.should_exit());
        }
        assert!(!click(&mut app, "Save and quit"));
        assert!(app.retry_failed && app.awaiting_save_choice());
        assert!(!click(&mut app, "Cancel quitting"));
        assert!(!app.quit_after_save && app.awaiting_save_choice());
        assert!(!click(&mut app, "Retry save"));
        assert!(!app.can_close());
        fs::remove_file(profile.join("Saves")).unwrap();
        assert!(!app.should_exit());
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
    let (position, original) = sample(&mut plain, xgc_sim::KeyCode::Space);
    assert_eq!(position, 7.);
    assert!(original > 0.);
    let profile = temp.join("XGC/Player").join(&id);
    fs::create_dir_all(&profile).unwrap();
    let file = profile.join("settings.json");
    fs::write(&file,r#"{"version":1,"language":"ru","volume":25,"quality":"Low","bindings":[{"target":{"Action":"Jump"},"key":"KeyJ"}]}"#).unwrap();
    let mut app = launch(&root);
    assert_eq!(app.render_settings.1.resolve(4).msaa, 1, "没有应用玩家画质");
    let (position, quiet) = sample(&mut app, xgc_sim::KeyCode::KeyJ);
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
    assert_eq!(sample(&mut launch(&root), xgc_sim::KeyCode::Space).0, 0.);
    assert_eq!(fs::read(root.join("input.ron")).unwrap(), defaults);
    assert!(!profile.join("Saves").exists());
    controller::verify(&root, &file);
    // 实窗回放必须在载入前就确定用途，否则首帧已经用了玩家改键和音量。
    fs::write(temp.join("keys"), "frames 1\n").unwrap();
    let replay = WindowReplay {
        state: Replay::open(&temp.join("keys"), &temp.join("out"), None, vec![]).unwrap(),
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
    assert_eq!(sample(&mut replay, xgc_sim::KeyCode::Space).0, 7.);
    // 指定语言和画幅只影响此次回放，第一步就必须和无头入口一致。
    fs::write(
        temp.join("portrait"),
        "frames 1\nviewport 640 720\nlanguage ja\n",
    )
    .unwrap();
    let recording = WindowReplay {
        state: Replay::open(
            &temp.join("portrait"),
            &temp.join("portrait-out"),
            None,
            vec![],
        )
        .unwrap(),
        started: Instant::now(),
        renders: 0,
    };
    let mut portrait = PlayerApp::new(
        Launch::new(&root, None, None).unwrap(),
        Default::default(),
        Some(recording),
    );
    assert_eq!(
        portrait.runner.as_ref().unwrap().preferences().language,
        xgc_host::Language::Japanese
    );
    assert_eq!(portrait.input.take_ui_input().viewport, Some([640, 720]));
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

#[test]
fn native_menu_six_languages_and_physical_sizes() {
    use winit::keyboard::KeyCode as Physical;
    use xgc_host::{window::words, Language};
    use xgc_world::UiElement;
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../acceptance/real-project/LanternHarbor-xgc");
    let mut app = launch(&project);
    let before = app.runner.as_ref().unwrap().world().state_hash();
    let output = env::var_os("XGC_PLAYER_UI_SHOTS").map(PathBuf::from);
    let gpu = output
        .as_ref()
        .map(|_| xgc_render::GpuContext::headless().unwrap());
    for size in [[1280, 720], [1440, 900], [1920, 1080]] {
        app.input.resize(size);
        assert_eq!(
            app.input
                .take_ui_input()
                .viewport
                .unwrap_or(xgc_sim::DEFAULT_UI_VIEWPORT),
            size
        );
        for lang in Language::ALL {
            assert!(!app.has_overlay());
            app.hardware_key(Physical::Escape, true, false);
            assert!(app.settings.is_open());
            assert!(app.tick(Duration::from_secs(1)).is_none());
            for (label, tag) in [
                (lang.native_name(), None),
                (lang.select(words::KEYS), Some("general")),
                (lang.select(words::PAD), Some("keys")),
                (lang.select(words::CANCEL), Some("controller")),
            ] {
                if tag == Some("keys") {
                    let menu = app.overlay(size);
                    let point = menu.center("E");
                    app.overlay_click(&menu, point, true);
                    app.overlay_click(&menu, point, false);
                    let chord = [Physical::ControlLeft, Physical::ShiftRight, Physical::KeyD];
                    for key in chord {
                        app.hardware_key(key, true, false);
                    }
                    for key in chord.into_iter().rev() {
                        app.hardware_key(key, false, false);
                    }
                }
                if tag == Some("controller") {
                    app.menu_pad(Some(Default::default()));
                    app.settings
                        .rebind_button(0, Some(xgc_sim::PadButton::South));
                    app.settings
                        .rebind_button(2, Some(xgc_sim::PadButton::South));
                }
                let layout = app.overlay(size);
                if let Some(tag) = tag {
                    let mut labels = Vec::new();
                    layout.world.for_each::<UiElement>(|_, e| {
                        if !e.text.is_empty() {
                            labels.push(e.text.clone());
                        }
                    });
                    assert!(labels.contains(&lang.select(words::SETTINGS).to_owned()));
                    if tag == "controller" {
                        assert!(labels.contains(&lang.select(words::SHARED).to_owned()));
                        assert_eq!(labels.iter().filter(|l| l.as_str() == "A").count(), 2);
                    }
                    if tag == "keys" {
                        assert!(
                            labels.contains(&"Ctrl+Shift+D".to_owned())
                                && labels.contains(&"W".to_owned())
                                && labels.contains(&lang.select(words::SHARED).to_owned())
                        );
                    }
                    if let (Some(gpu), Some(dir)) = (&gpu, &output) {
                        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
                            label: Some("player-ui"),
                            size: wgpu::Extent3d {
                                width: size[0],
                                height: size[1],
                                depth_or_array_layers: 1,
                            },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: wgpu::TextureFormat::Bgra8UnormSrgb,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                                | wgpu::TextureUsages::COPY_SRC,
                            view_formats: &[],
                        });
                        let runner = app.runner.as_ref().unwrap();
                        let renderer = app.renderer.as_mut().unwrap();
                        gpu.clear_texture_rgba(&texture, [0.06, 0.10, 0.17, 1.])
                            .unwrap();
                        renderer
                            .render_ui(gpu, &texture, &layout.world, runner.game_text())
                            .unwrap();
                        crate::view::write_png(
                            gpu,
                            &texture,
                            &dir.join(format!("player-{}-{tag}-{}.png", size[0], lang.code())),
                        )
                        .unwrap();
                    }
                }
                let pos = layout.center(label);
                app.overlay_click(&layout, pos, true);
                app.overlay_click(&layout, pos, false);
            }
            assert!(!app.modal());
        }
    }
    assert_eq!(app.frames, 0);
    assert_eq!(before, app.runner.as_ref().unwrap().world().state_hash());
}

#[test]
fn pointer_exit_keeps_key_capture_but_focus_loss_cancels_it() {
    use winit::keyboard::KeyCode as Physical;
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../acceptance/real-project/LanternHarbor-xgc");
    let mut app = launch(&project);
    app.hardware_key(Physical::Escape, true, false);
    let lang = app.settings.values().unwrap().language;
    let click = |app: &mut PlayerApp, text: &str| {
        let ui = app.overlay([1280, 720]);
        let pos = ui.center(text);
        app.overlay_click(&ui, pos, true);
        app.overlay_click(&ui, pos, false);
    };
    click(&mut app, lang.select(window::words::KEYS));
    click(&mut app, "E");
    app.menu.cursor_left();
    app.hardware_key(Physical::KeyJ, true, false);
    assert_eq!(
        app.settings.bindings(window::InputDevice::Keyboard)[0].label(),
        "J"
    );
    click(&mut app, "J");
    app.menu.clear_capture();
    app.hardware_key(Physical::KeyL, true, false);
    assert_eq!(
        app.settings.bindings(window::InputDevice::Keyboard)[0].label(),
        "J"
    );
    app.hardware_key(Physical::Escape, true, false);
    assert!(!app.modal());
    assert!(app.input.gameplay().keys.is_empty());
}

#[test]
fn keyboard_chord_keeps_both_modifiers_and_warns_about_simple_keys() {
    use window::InputDevice::Keyboard;
    use winit::keyboard::KeyCode as Key;
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../acceptance/real-project/LanternHarbor-xgc");
    let mut app = launch(&project);
    let click = |app: &mut PlayerApp, text: &str| {
        let ui = app.overlay([1280, 720]);
        let point = ui.center(text);
        app.overlay_click(&ui, point, true);
        app.overlay_click(&ui, point, false);
    };
    app.hardware_key(Key::Escape, true, false);
    let lang = app.settings.values().unwrap().language;
    click(&mut app, lang.select(window::words::KEYS));
    click(&mut app, "E");
    for key in [Key::ControlLeft, Key::ShiftRight, Key::KeyD] {
        app.hardware_key(key, true, false);
    }
    let rows = app.settings.bindings(Keyboard);
    assert_eq!(rows[0].label(), "Ctrl+Shift+D");
    assert!(rows[0].shared && rows[2].shared);
    click(&mut app, "Ctrl+Shift+D");
    app.menu.clear_capture();
    app.hardware_key(Key::KeyF, true, false);
    assert_eq!(app.settings.bindings(Keyboard)[0].label(), "Ctrl+Shift+D");
    click(&mut app, "Ctrl+Shift+D");
    app.hardware_key(Key::KeyF, true, false);
    assert_eq!(app.settings.bindings(Keyboard)[0].label(), "F");
    assert!(app.settings.bindings(Keyboard).iter().all(|r| !r.shared));
    app.hardware_key(Key::Escape, true, false);
    assert!(!app.modal());
    assert!(app.input.gameplay().keys.is_empty());
}

#[test]
fn stationary_hover_and_slider_do_not_request_new_frames() {
    use winit::keyboard::KeyCode as Physical;
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../acceptance/real-project/LanternHarbor-xgc");
    let mut app = launch(&project);
    app.hardware_key(Physical::Escape, true, false);
    let ui = app.overlay([1280, 720]);
    assert!(app.hover(&ui, Some([420., 210.])));
    for x in 421..493 {
        assert!(!app.hover(&ui, Some([x as f32, 210.])));
    }
    assert!(app.hover(&ui, Some([640., 210.])));
    assert!(app.hover(&ui, None));
    assert!(!app.hover(&ui, None));
    app.overlay_click(&ui, [640., 366.], true);
    assert_eq!(app.settings.values().unwrap().volume, 50);
    assert!(!app.hover(&ui, Some([641., 366.])));
    assert!(app.hover(&ui, Some([950., 366.])));
    assert!(app.settings.values().unwrap().volume > 90);
    app.overlay_click(&ui, [950., 366.], false);
    assert!(!app.hover(&ui, Some([640., 366.])));
    assert!(app.settings.values().unwrap().volume > 90);
}
#[test]
fn primary_touch_owns_the_menu_until_release_or_cancel() {
    use window::TouchPhase::*;
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../acceptance/real-project/LanternHarbor-xgc");
    let mut app = launch(&project);
    app.hardware_key(winit::keyboard::KeyCode::Escape, true, false);
    let lang = app.settings.values().unwrap().language;
    let menu = app.overlay([1280, 720]);
    let cancel = Some(menu.center(lang.select(window::words::CANCEL)));
    app.overlay_touch(&menu, 7, Start, cancel);
    app.overlay_touch(&menu, 9, Start, cancel);
    app.overlay_touch(&menu, 9, End, cancel);
    assert!(app.settings.is_open());
    app.overlay_touch(&menu, 7, Cancel, cancel);
    app.overlay_touch(&menu, 7, End, cancel);
    assert!(app.settings.is_open());
    app.overlay_touch(&menu, 10, Start, Some([323., 366.]));
    app.overlay_touch(&menu, 10, Move, Some([640., 366.]));
    app.overlay_touch(&menu, 10, End, Some([640., 366.]));
    assert_eq!(app.settings.values().unwrap().volume, 50);
    app.overlay_touch(&menu, 11, Start, cancel);
    app.overlay_touch(&menu, 11, End, cancel);
    assert!(!app.settings.is_open());
    assert_eq!(app.frames, 0);
    assert!(app.input.gameplay().mouse.is_empty());
}
