//! 用启动者认可的样例 DLL 验证实际工具栏和无头 Play，共用 Player 的逐步基准。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use xgc_base::EntityId;
use xgc_host::native::NativePluginTrust;
use xgc_reflect::Value;
use xgc_render::GpuContext;
use xgc_sim::{InputState, KeyCode};
use xgc_store::NativePluginGrant;

use super::{text, write_panel_screenshot, HierarchyUi};
use crate::EditorState;

const SCENE: &str = "scenes/components.json";
const SPINNER: EntityId = EntityId::from_raw(8);
const BOBBER: EntityId = EntityId::from_raw(9);
const LUA_SPINNER: EntityId = EntityId::from_raw(10);
const STEPS: usize = 300;
const ENTITIES: usize = 4;
const FINAL_HASH: u64 = 0x24cb_b54f_b1a0_9fc6;
const TRACE_HEADER: &str =
    "step\tgeneration\tscene\tentities\tworld_hash\tpcm_samples\tpcm_nonzero\tpcm_hash";

fn env_path(key: &str) -> PathBuf {
    std::env::var_os(key)
        .unwrap_or_else(|| panic!("请设置 {key}"))
        .into()
}

fn fixture_grants() -> [NativePluginGrant; 1] {
    [std::env::var("XGC_EDITOR_PLUGIN_TRUST")
        .expect("请显式设置可信样例的 XGC_EDITOR_PLUGIN_TRUST")
        .parse()
        .expect("授权格式为 DLL_SHA256:METADATA_SHA256")]
}

fn fixture_trust(grants: &[NativePluginGrant; 1]) -> NativePluginTrust<'_> {
    // SAFETY: 忽略测试由验收启动者显式运行，启动者须信任样例 DLL、依赖、ABI 和路径命名空间。
    // 授权只来自启动者提供的样例摘要对，不从项目声明、盘上 DLL 或 Player 轨迹生成。
    unsafe { NativePluginTrust::from_explicit_grants(grants) }
}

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

fn player_hashes(path: &Path) -> Vec<u64> {
    let content = fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("无法读取 Player 轨迹 {}：{err}", path.display()));
    let mut lines = content.lines();
    assert_eq!(lines.next(), Some(TRACE_HEADER));
    let scene = format!("{SCENE:?}");
    let hashes: Vec<_> = lines
        .enumerate()
        .map(|(index, line)| {
            let step = index + 1;
            let mut fields = line.split('\t');
            assert_eq!(fields.next().and_then(|s| s.parse().ok()), Some(step));
            assert_eq!(fields.next(), Some("0"), "Player 第 {step} 步意外切关");
            assert_eq!(fields.next(), Some(scene.as_str()), "Player 第 {step} 步");
            assert_eq!(fields.next().and_then(|s| s.parse().ok()), Some(ENTITIES));
            let hash = fields.next().expect("缺少 world_hash 列");
            assert_eq!(hash.len(), 16, "Player 第 {step} 步哈希格式不符");
            assert_eq!(fields.count(), 3, "Player 第 {step} 步列数不符");
            u64::from_str_radix(hash, 16).expect("world_hash 必须是十六进制")
        })
        .collect();
    assert_eq!(hashes.len(), STEPS);
    assert_eq!(hashes.last(), Some(&FINAL_HASH));
    hashes
}

type ProjectFiles = BTreeMap<PathBuf, (Vec<u8>, SystemTime)>;

fn project_files(root: &Path) -> ProjectFiles {
    fn visit(root: &Path, dir: &Path, files: &mut ProjectFiles) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                visit(root, &path, files);
            } else {
                assert!(kind.is_file(), "样例应只含目录和普通文件：{path:?}");
                files.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    (
                        fs::read(&path).unwrap(),
                        entry.metadata().unwrap().modified().unwrap(),
                    ),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(root, root, &mut files);
    files
}

fn assert_project_unchanged(root: &Path, before: &ProjectFiles) {
    let after = project_files(root);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>(),
        "Play 不能新增或删除项目文件"
    );
    for (path, (bytes, modified)) in before {
        let (after_bytes, after_modified) = &after[path];
        assert!(bytes == after_bytes, "文件字节改变：{path:?}");
        assert_eq!(modified, after_modified, "文件修改时间改变：{path:?}");
    }
}

fn click(ui: &mut HierarchyUi<'_>, label: &str) {
    let output = ui.frame(Vec::new());
    ui.click(text(&output, label));
}

fn tick(ui: &mut HierarchyUi<'_>, now: Instant) {
    // 面板夹具不持有视口或窗口。复用实际窗口的固定步入口，由测试控制时钟。
    ui.app.tick_play(&ui.ctx, now, None);
}

fn fixed_step() -> Duration {
    Duration::from_secs_f32(1.0 / 60.0)
}

fn assert_save_rejected(ui: &mut HierarchyUi<'_>, root: &Path) {
    let status = ui.app.status.clone();
    click(ui, "Save");
    assert_eq!(ui.app.status, status, "运行态的 Save 控件必须禁用");
    assert_eq!(ui.app.state.save().unwrap_err(), "Stop Play before saving");
    assert_eq!(
        ui.app
            .state
            .save_as(root.join("play-save-must-not-exist.json"))
            .unwrap_err(),
        "Stop Play before saving"
    );
}

fn assert_sample_step(state: &EditorState, host: &str, step: usize, expected: u64) {
    assert_eq!(
        state.world().state_hash(),
        expected,
        "{host} 第 {step} 步与 Player 不同"
    );
    assert_eq!(state.world().len(), ENTITIES, "{host} 第 {step} 步");
    assert_eq!(state.script_entity_count(), 1, "{host} 第 {step} 步");
    let runner = &state.play.as_ref().unwrap().runner;
    assert_eq!(runner.current_scene().as_deref(), Some(SCENE));
    assert_eq!(runner.scene_generation(), 0, "{host} 第 {step} 步");
}

#[test]
#[ignore = "需要启动者明确授权的 Windows 样例 DLL 和独立 Player 轨迹，不需要 GPU"]
fn native_plugin_editor_play_matches_player() {
    let root = env_path("XGC_EDITOR_PLUGIN_SAMPLE");
    let hashes = player_hashes(&env_path("XGC_EDITOR_PLUGIN_TRACE"));
    let state = EditorState::open(root.join(SCENE)).unwrap();
    let mut headless = EditorState::open(root.join(SCENE)).unwrap();
    // 打开作者场景会取得 Store 项目锁。快照钉住的是打开之后 Play/Stop 不写盘。
    let files = project_files(&root);
    let author_path = state.path().unwrap().to_owned();
    assert!(author_path.ends_with(SCENE));
    let original_hash = state.world().state_hash();

    let mut author = HierarchyUi::with_state(state, 1280);
    click(&mut author, "#9");
    assert_eq!(author.app.state.selected(), Some(BOBBER));
    let bobber = author
        .app
        .state
        .inspector()
        .into_iter()
        .find(|row| row.name == "behaviors.bobber")
        .expect("未授权的编辑态也应能读取 Bobber 描述");
    let amplitude = bobber
        .fields
        .into_iter()
        .find(|row| row.schema.name == "amplitude")
        .expect("Bobber 描述缺少 amplitude")
        .value;
    let changed = Value::F64(0.25);
    assert_ne!(amplitude, changed);
    for value in [changed.clone(), amplitude] {
        author
            .app
            .state
            .edit_field(BOBBER, bobber.id, "amplitude", value)
            .unwrap();
    }
    // 两次作者编辑留下真正的撤销记录，但运行值恢复为 Player 基准的输入。
    let draft = author.app.state.world().world_data();
    assert!(author.app.state.is_dirty());
    assert!(author.app.state.can_undo());
    assert_eq!(author.app.state.world().state_hash(), original_hash);
    click(&mut author, "Play");
    assert!(!author.app.state.is_playing());
    let error = author
        .app
        .status
        .as_deref()
        .expect("未授权 Play 必须报告原因");
    assert!(error.contains("缺少授权"), "{error}");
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
            .get_field(BOBBER, xgc_world::ComponentId(bobber.id), "amplitude"),
        Some(changed)
    );
    click(&mut ui, "Redo");
    assert_eq!(ui.app.state.world().world_data(), draft);

    let clean = headless.world().world_data();
    headless.play(trust).unwrap();
    for (index, hash) in hashes.into_iter().enumerate() {
        let step = index + 1;
        assert_eq!(
            headless.advance_play(fixed),
            Ok(Some(fixed)),
            "无头第 {step} 步"
        );
        assert_sample_step(&headless, "无头", step, hash);
    }
    headless.stop();
    assert_eq!(headless.world().world_data(), clean);
    assert_project_unchanged(&root, &files);
}

#[test]
#[ignore = "需要带坏关及同场景重开输入的真实 Windows 样例 DLL；用外部日志核对 Start/Destroy"]
fn native_plugin_editor_play_scene_transition() {
    let root = env_path("XGC_EDITOR_PLUGIN_TRANSITION");
    // 项目清单的默认入口并不是 components，必须从已登记的世界文件打开。
    let mut editor = EditorState::open(root.join(SCENE)).unwrap();
    let files = project_files(&root);
    let author_path = editor.path().unwrap().to_owned();
    let draft = editor.world().world_data();
    let bobber = EntityId::from_raw(9);
    editor.select(Some(bobber));
    let grants = fixture_grants();
    editor.play(fixture_trust(&grants)).unwrap();
    assert_eq!(editor.selected(), Some(bobber));
    let fixed = fixed_step();

    // 来自 Player 的三步独立轨迹。使用运行态输入边沿，不能用会丢弃边沿的暂停 Step。
    for (index, (key, generation, selection, hash)) in [
        (Some(KeyCode::KeyE), 0, Some(bobber), 0xb121_9076_b1a0_9fc6),
        (Some(KeyCode::KeyR), 1, None, 0x0a70_5e8f_b1a0_9fc6),
        (None, 1, None, 0xb121_9076_b1a0_9fc6),
    ]
    .into_iter()
    .enumerate()
    {
        editor.apply_input(&InputState {
            keys: key.into_iter().collect(),
            ..Default::default()
        });
        let step = index + 1;
        assert_eq!(
            editor.advance_play(fixed),
            Ok(Some(fixed)),
            "切关第 {step} 步"
        );
        assert_eq!(
            editor.play_scene_generation(),
            Some(generation),
            "第 {step} 步代际"
        );
        assert_eq!(editor.selected(), selection, "第 {step} 步选择");
        assert_eq!(
            editor.path(),
            Some(author_path.as_path()),
            "第 {step} 步作者路径"
        );
        assert_eq!(
            editor
                .play
                .as_ref()
                .unwrap()
                .runner
                .current_scene()
                .as_deref(),
            Some(SCENE)
        );
        assert_eq!(editor.world().state_hash(), hash, "第 {step} 步运行状态");
    }
    assert_eq!(editor.script_entity_count(), 1);
    assert_eq!(editor.world().len(), ENTITIES);
    editor.stop();
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(editor.selected(), Some(bobber));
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
            text(&output, "Save");
            text(&output, "behaviors.bobber");
            let path = out.join(format!("native-play-{mode}-{width}x720.png"));
            write_panel_screenshot(&gpu, &ui.ctx, output, [width, 720], &path);
            println!("Editor Play 面板截图：{}", path.display());
        }
    }
}
