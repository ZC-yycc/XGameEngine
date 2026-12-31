//! 保留真实工具栏输入和画面断言。固定步与文件一致性由同一批无窗口检查复用。
use super::{text, write_panel_screenshot, HierarchyUi};
use crate::{
    play::native_tests::{
        assert_project_unchanged, assert_sample_step, edit_and_restore, env_path, fixed_step,
        fixture_grants, fixture_trust, player_hashes, project_files, BOBBER, LUA_SPINNER, SCENE,
        SPINNER,
    },
    EditorState,
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use xgc_render::GpuContext;

#[test]
#[ignore = "Windows XGame 与启动者提供的样例授权，GPU 只读查看，不进入 Play"]
fn plugin_inspector_at_three_widths() {
    use super::{
        egui,
        gpu::{frames, press},
        key, visible_text, EditorApp,
    };
    let root = env_path("XGC_EDITOR_PLUGIN_SAMPLE");
    let out = env_path("XGC_PLUGIN_OUTPUT");
    let files = project_files(&root);
    let grants = fixture_grants();
    for width in [1280, 1440, 1920] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let mut state = EditorState::load(&root.join(SCENE), false).unwrap();
        state.select(Some(SPINNER));
        let before = state.world().world_data();
        let mut frame = frames(width);
        let mut app = EditorApp::new(state, Default::default());
        app.field_query = "反向".into();
        app.object_query = "Rust".into();
        frame(&mut app, vec![], None);
        let (inspector, area) = frame(&mut app, vec![], Some(&shot("spinner")));
        let field = text(&inspector, "speed (°/s)");
        press(width, &mut frame, &mut app, "speed (°/s)", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Plugin Details",
            Some(&shot("field")),
        );
        let (source, canvas) = frame(&mut app, vec![], Some(&shot("source")));
        assert_eq!(canvas, area);
        for label in [
            "Plugins/behaviors.json",
            "Plugins/behaviors.dll",
            "Startup trust missing",
            "Plugin files match",
            "RustSpinner #8",
            "Default 75 °/s",
        ] {
            text(&source, label);
        }
        assert!(visible_text(&source, "Add Component").is_none());
        let refresh = text(&source, "Verify Again");
        for _ in 0..3 {
            assert_eq!(
                text(&frame(&mut app, vec![], None).0, "Verify Again"),
                refresh
            );
        }
        frame(&mut app, vec![key(egui::Key::Escape)], None);
        let (back, _) = frame(&mut app, vec![], None);
        assert_eq!(text(&back, "speed (°/s)"), field);
        text(&back, "behaviors.spinner.speed");
        assert_eq!(app.field_query, "反向");
        assert_eq!(app.object_query, "Rust");
        assert_eq!(app.state.selected(), Some(SPINNER));
        app.play_trust = fixture_trust(&grants);
        press(width, &mut frame, &mut app, "behaviors-demo", None);
        press(width, &mut frame, &mut app, "behaviors.bobber", None);
        let (screen, canvas) = frame(&mut app, vec![], Some(&shot("bobber")));
        assert_eq!(canvas, area);
        for label in [
            "Startup trust matched",
            "Default 0.6 m",
            "Default 0.5 Hz",
            "RustBobber #9",
        ] {
            text(&screen, label);
        }
        press(width, &mut frame, &mut app, "RustBobber #9", None);
        assert_eq!(app.state.selected(), Some(BOBBER));
        let (screen, _) = frame(&mut app, vec![], Some(&shot("located")));
        text(&screen, "amplitude (m)");
        text(&screen, "hz (Hz)");
        text(&screen, "0.60");
        text(&screen, "0.50");
        assert!(app.object_query.is_empty());
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.can_undo() && !app.state.is_dirty() && !app.state.is_playing());
    }
    assert_project_unchanged(&root, &files);
}

fn click(ui: &mut HierarchyUi<'_>, label: &str) {
    let output = ui.frame(Vec::new());
    ui.click(text(&output, label));
}

fn tick(ui: &mut HierarchyUi<'_>, now: Instant) {
    // 面板夹具不持有视口或窗口。复用实际窗口的固定步入口，由测试控制时钟。
    ui.app.tick_play(&ui.ctx, now, None);
}

fn assert_save_rejected(ui: &mut HierarchyUi<'_>, root: &Path) {
    let output = ui.frame(Vec::new());
    assert!(super::visible_text(&output, "Save").is_none());
    text(&output, "Play copy");
    assert_eq!(ui.app.state.save().unwrap_err(), "Stop Play before saving");
    assert_eq!(
        ui.app
            .state
            .save_as(root.join("play-save-must-not-exist.json"))
            .unwrap_err(),
        "Stop Play before saving"
    );
}

#[test]
#[ignore = "需要启动者明确授权的 Windows 样例 DLL 和独立 Player 轨迹，不需要 GPU"]
fn native_plugin_toolbar_tracks_player() {
    let root = env_path("XGC_EDITOR_PLUGIN_SAMPLE");
    let hashes = player_hashes(&env_path("XGC_EDITOR_PLUGIN_TRACE"), false);
    let state = EditorState::open(root.join(SCENE)).unwrap();
    // 打开作者场景会取得 Store 项目锁。快照钉住的是打开之后 Play/Stop 不写盘。
    let files = project_files(&root);
    let author_path = state.path().unwrap().to_owned();
    assert!(author_path.ends_with(SCENE));
    let original_hash = state.world().state_hash();

    let mut author = HierarchyUi::with_state(state, 1280);
    click(&mut author, "#9");
    assert_eq!(author.app.state.selected(), Some(BOBBER));
    let (component, changed, draft) = edit_and_restore(&mut author.app.state);
    click(&mut author, "Play");
    assert!(!author.app.state.is_playing());
    let error = author
        .app
        .status
        .as_deref()
        .expect("未授权 Play 必须报告原因");
    assert!(
        error.contains("Missing startup grant") && error.contains("Play Log"),
        "{error}"
    );
    assert_eq!(author.app.state.world().world_data(), draft);

    let grants = fixture_grants();
    let trust = fixture_trust(&grants);
    let mut ui = HierarchyUi::with_trust(author.app.state, 1280, trust);
    let mut now = Instant::now();
    let fixed = fixed_step();
    click(&mut ui, "Play");
    assert!(ui.app.state.is_playing(), "{:?}", ui.app.status);
    assert!(!ui.app.state.is_paused());
    assert_eq!(ui.app.state.selected(), Some(BOBBER));
    assert_eq!(ui.app.state.world().state_hash(), original_hash);
    assert_save_rejected(&mut ui, &root);
    let spinner = ui.app.state.entity_rotation(SPINNER).unwrap();
    let bobber_y = ui.app.state.entity_position(BOBBER).unwrap()[1];
    let lua = ui.app.state.entity_rotation(LUA_SPINNER).unwrap();
    tick(&mut ui, now);
    now += fixed;
    tick(&mut ui, now);
    assert_sample_step(&ui.app.state, "egui", 1, hashes[0]);
    assert_ne!(
        ui.app.state.entity_rotation(SPINNER).unwrap(),
        spinner,
        "Spinner 首步未转"
    );
    assert!(
        ui.app.state.entity_position(BOBBER).unwrap()[1] > bobber_y,
        "Bobber 首步未上浮"
    );
    assert_ne!(
        ui.app.state.entity_rotation(LUA_SPINNER).unwrap(),
        lua,
        "Lua 首步未转"
    );

    click(&mut ui, "Pause");
    assert!(ui.app.state.is_paused());
    assert_save_rejected(&mut ui, &root);
    tick(&mut ui, now);
    let paused = ui.app.state.world().world_data();
    now += Duration::from_secs(10);
    tick(&mut ui, now);
    assert_eq!(ui.app.state.advance_play(fixed), Ok(None));
    assert_eq!(
        ui.app.state.world().world_data(),
        paused,
        "暂停时经过的时间不能推进世界"
    );
    click(&mut ui, "Step");
    assert!(ui.app.state.is_paused());
    assert_sample_step(&ui.app.state, "egui Step", 2, hashes[1]);

    click(&mut ui, "Resume");
    assert!(!ui.app.state.is_paused());
    tick(&mut ui, now);
    assert_sample_step(&ui.app.state, "egui Resume 不得追赶暂停时间", 2, hashes[1]);
    for (index, &hash) in hashes.iter().enumerate().skip(2) {
        now += fixed;
        tick(&mut ui, now);
        assert_sample_step(&ui.app.state, "egui", index + 1, hash);
    }
    click(&mut ui, "#8");
    assert_eq!(ui.app.state.selected(), Some(SPINNER));
    click(&mut ui, "Stop");
    tick(&mut ui, now);
    assert!(!ui.app.state.is_playing());
    assert_eq!(ui.app.state.world().world_data(), draft);
    assert_eq!(ui.app.state.path(), Some(author_path.as_path()));
    assert_eq!(ui.app.state.selected(), Some(BOBBER));
    assert!(ui.app.state.is_dirty());
    click(&mut ui, "Undo");
    assert_eq!(
        ui.app
            .state
            .world()
            .get_field(BOBBER, xgc_world::ComponentId(component), "amplitude"),
        Some(changed)
    );
    click(&mut ui, "Redo");
    assert_eq!(ui.app.state.world().world_data(), draft);

    assert_project_unchanged(&root, &files);
}

#[test]
#[ignore = "需要样例 DLL 和 GPU，将三档真实 egui 面板截图写入 XGC_EDITOR_PLUGIN_SHOTS"]
fn native_plugin_editor_play_panel_screenshots() {
    let root = env_path("XGC_EDITOR_PLUGIN_SAMPLE");
    let out = env_path("XGC_EDITOR_PLUGIN_SHOTS");
    let grants = fixture_grants();
    let trust = fixture_trust(&grants);
    let gpu = GpuContext::headless().unwrap();
    fs::create_dir_all(&out).unwrap();
    for width in [1280, 1440, 1920] {
        for (mode, running, paused) in [
            ("edit", false, false),
            ("play", true, false),
            ("paused", true, true),
        ] {
            let mut state = EditorState::open(root.join(SCENE)).unwrap();
            state.select(Some(BOBBER));
            if running {
                state.play(trust).unwrap();
                assert_eq!(state.advance_play(fixed_step()), Ok(Some(fixed_step())));
            }
            if paused {
                state.pause();
            }
            // renderer 每张新建，必须从新 Context 的首帧拿到完整字体纹理。
            let mut ui = HierarchyUi::with_trust(state, width, trust);
            let output = ui.frame(Vec::new());
            text(&output, if paused { "Resume" } else { "Pause" });
            text(&output, "Step");
            text(&output, "Stop");
            if running {
                text(&output, "Play copy");
                text(&output, "Step 1");
                assert!(super::visible_text(&output, "Save").is_none());
            } else {
                text(&output, "Save");
                assert!(super::visible_text(&output, "Play copy").is_none());
            }
            text(&output, "behaviors.bobber");
            let path = out.join(format!("native-play-{mode}-{width}x720.png"));
            write_panel_screenshot(&gpu, &ui.ctx, output, [width, 720], &path);
            println!("Editor Play 面板截图：{}", path.display());
        }
    }
}
