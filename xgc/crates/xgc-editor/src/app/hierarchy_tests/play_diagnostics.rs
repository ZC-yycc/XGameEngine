//! 通过真实工具栏和可控的脚本扫描时钟复验 Play 错误与作者草稿的边界。
mod recovery;
use super::{egui, text, unsaved::click, visible_text, EditorState, EntityId, HierarchyUi};
use crate::{app::first_frame_tests::static_project, scratch::Scratch};
use std::{fs, path::Path, time::Instant};
use xgc_reflect::{Component, Value};
use xgc_world::{AudioSource, Script, Transform, World};

const SCRIPT: &str = "Scripts/计数.lua";
const REFERENCE: &str = "guid://aabbccdd11223344556677889900eeff";
const ID: EntityId = EntityId::from_raw(1);
const START: &str = r#"function start(ctx) state_set(ctx, 'n', 0) end
function update(ctx)
 local n = state_get(ctx, 'n') + 1
 state_set(ctx, 'n', n)
 set_pos(ctx, n, 0, 0)
end"#;
const FIXED: &str = r#"function start(ctx) state_set(ctx, 'n', 999) end
function update(ctx)
 local n = state_get(ctx, 'n') + 10
 state_set(ctx, 'n', n)
 set_pos(ctx, n, 0, 0)
end"#;

fn fixture(root: &Path, code: &str) {
    fixture_with_slots(root, code, vec![REFERENCE.into()]);
}

fn fixture_with_slots(root: &Path, code: &str, paths: Vec<String>) {
    fs::create_dir_all(root.join("Scripts")).unwrap();
    fs::write(root.join(SCRIPT), code).unwrap();
    fs::write(
        root.join(format!("{SCRIPT}.meta")),
        r#"(guid: "aabbccdd11223344556677889900eeff")"#,
    )
    .unwrap();
    let mut world = World::new();
    world.reserve_entity_ids(1);
    let key = world.spawn((Transform::default(), Script { paths }));
    assert_eq!(world.entity(key), Some(ID));
    xgc_store::save_world(&root.join("showcase.json"), &world.world_data()).unwrap();
}

pub(super) fn editor(code: &str) -> (Scratch, HierarchyUi<'static>) {
    let tmp = static_project();
    fixture(&tmp.0, code);
    let state = EditorState::open(&tmp.0).unwrap();
    (tmp, HierarchyUi::with_state(state, 1280))
}

fn paused(ui: &mut HierarchyUi<'_>) {
    click(ui, "Play");
    click(ui, "Pause");
    click(ui, "Step");
    assert!(ui.app.state.is_paused());
}

fn scan(ui: &mut HierarchyUi<'_>) {
    let now = Instant::now();
    ui.app.next_script_scan = Some(now);
    ui.app.poll_play_scripts(&ui.ctx, now);
}

fn broken() -> String {
    format!("{}local = 10\n", "-- 上一行\n".repeat(36))
}

#[test]
fn damaged_slot_reports_path_and_keeps_running_world() {
    let (tmp, mut ui) = editor(
        r#"
        local frame=0
        function update(ctx)
            frame=frame+1
            if frame==1 then
                set_pos(ctx,9,0,0)
                save_set(ctx,"chapter",12)
                load_game(ctx,"bad")
            else
                assert(pos(ctx).x==9 and save_get(ctx,"chapter")==12)
                set_pos(ctx,10,0,0)
            end
        end"#,
    );
    let state = &mut ui.app.state;
    let profile = xgc_store::UserData::at(
        &tmp.0,
        xgc_store::DataScope::Preview,
        &state.project.as_ref().unwrap().manifest().game_id,
    );
    let dir = profile.root().unwrap().join("Saves");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("bad.sav"), b"broken").unwrap();
    state.play(Default::default()).unwrap();
    state.pause();
    state.play.as_mut().unwrap().runner.set_user_data(profile);
    state.step().unwrap();
    state.step().unwrap();
    let world = state.world();
    assert_eq!(
        world
            .get::<Transform>(world.key(ID).unwrap())
            .unwrap()
            .position[0],
        10.
    );
    state.stop();
    assert_eq!(state.play_log.entries.len(), 1);
    let issue = &state.play_log.entries[0].1;
    assert!(
        issue.message.contains("读档失败") && issue.message.contains("bad.sav"),
        "{}",
        issue.message
    );
    assert_eq!(fs::read(dir.join("bad.sav")).unwrap(), b"broken");
    assert!(!state.is_dirty());
}

#[test]
fn duplicate_script_slots_keep_their_own_location() {
    use crate::resource_ops::Binding;
    let tmp = static_project();
    fixture_with_slots(
        &tmp.0,
        &broken(),
        vec![REFERENCE.into(), String::new(), REFERENCE.into()],
    );
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.play(Default::default()).unwrap();
    state.pause();
    assert!(state.step().is_err());
    assert_eq!(state.play_log.entries.len(), 2);
    for (entry, slot) in state.play_log.entries.iter().zip([0, 2]) {
        assert_eq!(
            entry.1.binding(&state),
            Some((ID, Binding::Script(Some(slot))))
        );
    }
}

#[test]
fn syntax_failure_survives_step_and_fix_keeps_state_and_undo() {
    let (tmp, mut ui) = editor(START);
    let scene = tmp.0.join("showcase.json");
    let before = fs::read(&scene).unwrap();
    ui.app
        .state
        .edit_field(ID, Transform::ID.0, "position", Value::Vec3([7., 0., 0.]))
        .unwrap();
    ui.app.state.select(None);
    paused(&mut ui);
    let x = |ui: &HierarchyUi<'_>| ui.app.state.entity_position(ID).unwrap()[0];
    assert_eq!(x(&ui), 1.);
    fs::write(tmp.0.join(SCRIPT), broken()).unwrap();
    scan(&mut ui);
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap()
        .contains("Script reload failed"));
    click(&mut ui, "Step");
    assert_eq!(x(&ui), 2.);
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap()
        .starts_with("Step 2   State "));
    click(&mut ui, "Play Log");
    let log = ui.frame(vec![]);
    text(&log, "Reload failed");
    text(&log, "showcase.json   Step 1   #1");
    text(&log, "Scripts/计数.lua   Line 37");
    text(&log, "Running previous script");
    let digest = |code: &str| xgc_asset::content_digest(code.as_bytes());
    let event = ui.app.state.play_log.entries[0].1.script.as_ref().unwrap();
    assert_eq!(event.active, Some(digest(START)));
    assert_eq!(event.attempted, Some(digest(&broken())));
    assert_eq!(event.line_text.as_deref(), Some("local = 10"));
    text(&log, &format!("Active   {}", &digest(START)[..8]));
    text(&log, &format!("Attempt   {}", &digest(&broken())[..8]));
    click(&mut ui, "View Source");
    assert_eq!(ui.app.state.selected(), Some(ID));
    text(&ui.frame(vec![]), "local = 10");
    click(&mut ui, "Close Source");
    fs::write(tmp.0.join(SCRIPT), FIXED).unwrap();
    scan(&mut ui);
    let log = ui.frame(vec![]);
    text(&log, "计数.lua");
    text(&log, "Reloaded");
    assert!(visible_text(&log, "Running previous script").is_none());
    let entries = &ui.app.state.play_log.entries;
    let failed = entries[0].1.script.as_ref().unwrap();
    assert_eq!(failed.recovered, Some(2));
    assert_eq!(failed.attempted, Some(digest(&broken())));
    assert_eq!(
        entries[1].1.script.as_ref().unwrap().active,
        Some(digest(FIXED))
    );
    text(&log, "Reload failed");
    text(
        &log,
        "State and lifecycle retained. Start did not run again.",
    );
    click(&mut ui, "Step");
    assert_eq!(x(&ui), 12.);
    click(&mut ui, "Errors (1)");
    let filtered = ui.frame(vec![]);
    text(&filtered, "Reload failed");
    assert!(visible_text(&filtered, "Reloaded").is_none());
    click(&mut ui, "View Source");
    text(&ui.frame(vec![]), "File changed. Line 37 no longer exists.");
    click(&mut ui, "Close Source");
    click(&mut ui, "Stop");
    assert_eq!(x(&ui), 7.);
    assert!(ui.app.state.selected().is_none());
    assert!(ui.app.state.is_dirty());
    text(&ui.frame(vec![]), "Reload failed");
    click(&mut ui, "Undo");
    assert_eq!(x(&ui), 0.);
    assert!(!ui.app.state.is_dirty());
    assert_eq!(before, fs::read(&scene).unwrap());
}

#[test]
fn initial_error_is_folded_searchable_and_recoverable() {
    let (tmp, mut ui) = editor(&broken());
    paused(&mut ui);
    click(&mut ui, "Step");
    click(&mut ui, "Play Log");
    let output = ui.frame(vec![]);
    text(&output, "Script load failed");
    text(&output, "×2");
    text(&output, "showcase.json   Step 2   #1");
    click(&mut ui, "Collapse");
    text(&ui.frame(vec![]), "showcase.json   Step 1   #1");
    click(&mut ui, "Search logs");
    ui.frame(vec![egui::Event::Text("not-found".into())]);
    text(&ui.frame(vec![]), "No matching events");
    fs::write(tmp.0.join(SCRIPT), START).unwrap();
    click(&mut ui, "Step");
    assert_eq!(ui.app.state.entity_position(ID).unwrap()[0], 1.);
    click(&mut ui, "Clear");
    text(&ui.frame(vec![]), "No Play events");
}

#[test]
fn runtime_error_pauses_the_clock_and_links_the_hook_line() {
    let (_tmp, mut ui) = editor("function update(ctx)\n error('hook failed')\nend");
    click(&mut ui, "Play");
    let start = Instant::now();
    for t in [0, 20] {
        ui.app
            .tick_play(&ui.ctx, start + std::time::Duration::from_millis(t), None);
    }
    assert!(ui.app.state.is_paused());
    click(&mut ui, "Play Log");
    let screen = ui.frame(vec![]);
    text(&screen, "Runtime error");
    text(&screen, "Scripts/计数.lua   Line 2");
    click(&mut ui, "View Source");
    assert!(
        ui.app.prompt.is_none(),
        "Source must leave Play Log interactive"
    );
    let details = ui.frame(vec![]);
    let source = text(&details, " error('hook failed')");
    assert!(source.x > text(&details, "View Source").x);
    click(&mut ui, "Stop");
    assert!(!ui.app.state.is_playing());
    click(&mut ui, "Clear");
    let cleared = ui.frame(vec![]);
    text(&cleared, "No Play events");
    assert!(visible_text(&cleared, "Close Source").is_none());
}

#[test]
fn missing_clip_opens_the_original_field_only_after_stop() {
    let tmp = static_project();
    let mut world = World::new();
    world.reserve_entity_ids(1);
    world.spawn((AudioSource {
        clip: "gone.wav".into(),
        ..Default::default()
    },));
    xgc_store::save_world(&tmp.0.join("showcase.json"), &world.world_data()).unwrap();
    fs::create_dir_all(tmp.0.join("Resources")).unwrap();
    xgc_sim::write_wav_mono(&tmp.0.join("Resources/ok.wav"), 8000, &[0.; 16]).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    paused(&mut ui);
    click(&mut ui, "Play Log");
    let out = ui.frame(vec![]);
    text(&out, "Missing asset");
    assert!(visible_text(&out, "Fix Reference").is_none());
    click(&mut ui, "Find Entity");
    assert_eq!(ui.app.state.selected(), Some(ID));
    click(&mut ui, "Stop");
    click(&mut ui, "Fix Reference");
    click(&mut ui, "Resources/ok.wav");
    click(&mut ui, "Apply Audio");
    let clip = |ui: &HierarchyUi<'_>| {
        crate::resource_ops::Binding::Audio
            .current(&ui.app.state, ID)
            .unwrap()
            .to_owned()
    };
    assert_eq!(clip(&ui), "Resources/ok.wav");
    assert!(visible_text(&ui.frame(vec![]), "Fix Reference").is_none());
    click(&mut ui, "Undo");
    assert_eq!(clip(&ui), "gone.wav");
}

#[test]
fn untrusted_plugin_explains_how_to_restart_without_granting_access() {
    let tmp = static_project();
    let manifest = tmp.0.join("project.xgc");
    let mut project = xgc_store::load_project(&manifest).unwrap();
    let metadata = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/behaviors-plugin/plugin.json"
    ));
    fs::write(tmp.0.join("plugin.json"), metadata).unwrap();
    let digest = |bytes: &[u8]| {
        xgc_base::sha256(bytes)
            .unwrap()
            .iter()
            .fold(String::new(), |mut s, b| {
                use std::fmt::Write;
                write!(s, "{b:02x}").unwrap();
                s
            })
    };
    let dll = b"invalid library";
    fs::write(tmp.0.join("fixture.dll"), dll).unwrap();
    project
        .native_plugins
        .push(xgc_store::NativePluginDeclaration {
            metadata: "plugin.json".into(),
            metadata_sha256: digest(metadata),
            library: "fixture.dll".into(),
            library_sha256: digest(dll),
        });
    xgc_store::save_project(&manifest, &project).unwrap();
    let before = fs::read(&manifest).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Play");
    assert!(!ui.app.state.is_playing());
    assert!(ui.app.status.as_deref().unwrap().contains("native_plugins"));
    click(&mut ui, "Play Log");
    click(&mut ui, "Search logs");
    ui.frame(vec![egui::Event::Text("fixture.dll".into())]);
    let rejected = ui.frame(vec![]);
    text(&rejected, "Native plugin");
    text(&rejected, "behaviors-demo");
    text(&rejected, "Missing startup grant");
    assert!(ui.app.status.as_deref().unwrap().is_ascii());
    click(&mut ui, "Plugin Trust");
    assert!(
        ui.app.prompt.is_none(),
        "Trust help must leave Play Log interactive"
    );
    let record = click(&mut ui, "Copy Report").platform_output.copied_text;
    for item in [
        "behaviors-demo",
        "fixture.dll",
        "plugin.json",
        "Missing startup grant",
        "Direct imports unavailable",
    ] {
        assert!(record.contains(item), "{record}");
    }
    assert!(!record.contains("--trust-native-plugin"));
    assert!(visible_text(&ui.frame(vec![]), "Trust").is_none());
    fs::write(tmp.0.join("fixture.dll"), b"changed").unwrap();
    click(&mut ui, "Verify Again");
    let stale = click(&mut ui, "Copy Report").platform_output.copied_text;
    assert!(
        stale.contains("Plugin file verification failed") && stale.contains("fixture.dll"),
        "{stale}"
    );
    fs::write(tmp.0.join("fixture.dll"), dll).unwrap();
    click(&mut ui, "Verify Again");
    let repaired = click(&mut ui, "Copy Report").platform_output.copied_text;
    assert_eq!(record, repaired);
    click(&mut ui, "Back to Log");
    text(&ui.frame(vec![]), "behaviors-demo");
    text(&ui.frame(vec![]), "fixture.dll");
    click(&mut ui, "Play");
    assert!(!ui.app.state.is_playing());
    assert_eq!(before, fs::read(manifest).unwrap());
}

#[test]
fn scene_switch_keeps_the_origin_of_each_error_and_respects_a_dirty_draft() {
    let tmp = static_project();
    fixture(&tmp.0,"function update(ctx) load_scene(ctx,'empty.json') end\nfunction on_destroy(ctx) error('leaving') end");
    let mut target = World::new();
    target.reserve_entity_ids(2);
    target.spawn((Script {
        paths: vec!["Scripts/missing.lua".into()],
    },));
    xgc_store::save_world(&tmp.0.join("empty.json"), &target.world_data()).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.app
        .state
        .edit_field(ID, Transform::ID.0, "position", Value::Vec3([9., 0., 0.]))
        .unwrap();
    // 预检时资源应完整。只在切换成功后、首次脚本挂载前模拟删除。
    let missing = tmp.0.join("Scripts/missing.lua");
    fs::write(&missing, "function update(ctx) end").unwrap();
    paused(&mut ui);
    assert_eq!(ui.app.state.play_scene_generation(), Some(1));
    fs::remove_file(missing).unwrap();
    click(&mut ui, "Step");
    click(&mut ui, "Play Log");
    let screen = ui.frame(vec![]);
    text(&screen, "empty.json   Step 2   #2");
    text(&screen, "showcase.json   Step 1   #1");
    click(&mut ui, "Stop");
    click(&mut ui, "Open Scene");
    click(&mut ui, "Cancel");
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(ui.app.state.current_scene(), Some("showcase.json"));
    click(&mut ui, "Open Scene");
    click(&mut ui, "Save and Open");
    assert_eq!(ui.app.state.current_scene(), Some("empty.json"));
    click(&mut ui, "Fix Reference");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(2)));
    assert!(ui.app.windows.picker.is_some() && ui.app.prompt.is_none());
    text(&ui.frame(vec![]), "Select Script");
}

#[test]
fn batch_error_does_not_blame_an_arbitrary_member() {
    let (tmp, mut ui) =
        editor("local M={}\nfunction M.update(batch) error('batch failed') end\nreturn M");
    paused(&mut ui);
    click(&mut ui, "Play Log");
    let out = ui.frame(vec![]);
    text(&out, "showcase.json   Step 1");
    text(&out, "Scripts/计数.lua   Line 2");
    assert!(visible_text(&out, "Find Entity").is_none());
    fs::write(tmp.0.join(SCRIPT), broken()).unwrap();
    scan(&mut ui);
    text(&ui.frame(vec![]), "Reload failed");
    fs::write(
        tmp.0.join(SCRIPT),
        "local M={}\nfunction M.update(batch) end\nreturn M",
    )
    .unwrap();
    scan(&mut ui);
    text(
        &ui.frame(vec![]),
        "Batch callbacks changed. Module state and members retained.",
    );
    click(&mut ui, "Step");
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap()
        .starts_with("Step 2   State "));
}

#[test]
#[ignore = "需要 GPU、已准备的 XGC_SAVE_PROJECT 和可写的 XGC_PLAY_OUTPUT"]
fn play_log_and_source_at_three_widths() {
    use super::{gpu::press, EditorApp};
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_PLAY_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        {
            let mut app =
                EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
            let mut frame = super::gpu::frames(width);
            press(width, &mut frame, &mut app, "Play", None);
            assert!(!app.state.is_playing());
            press(width, &mut frame, &mut app, "Play Log", None);
            press(
                width,
                &mut frame,
                &mut app,
                "Plugin Trust",
                Some(&shot("plugin")),
            );
            press(width, &mut frame, &mut app, "Imports", Some(&shot("trust")));
            let (out, _) = frame(&mut app, vec![], Some(&shot("imports")));
            let names = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ");
            assert!(
                names.to_ascii_lowercase().contains("kernel32.dll"),
                "{names}"
            );
            press(width, &mut frame, &mut app, "Steps", None);
            press(
                width,
                &mut frame,
                &mut app,
                "Back to Log",
                Some(&shot("steps")),
            );
            frame(&mut app, vec![], Some(&shot("back")));
        }
        let tmp = static_project();
        fixture(&tmp.0, START);
        let mut app = EditorApp::new(EditorState::open(&tmp.0).unwrap(), Default::default());
        app.state.play(Default::default()).unwrap();
        app.state.pause();
        let mut frame = super::gpu::frames(width);
        press(width, &mut frame, &mut app, "Step", None);
        let reload = |app: &mut EditorApp<'_>, code: &str| {
            fs::write(tmp.0.join(SCRIPT), code).unwrap();
            let now = Instant::now();
            app.next_script_scan = Some(now);
            app.poll_play_scripts(&egui::Context::default(), now);
        };
        reload(&mut app, &broken());
        press(width, &mut frame, &mut app, "Step", None);
        press(width, &mut frame, &mut app, "Play Log", None);
        press(
            width,
            &mut frame,
            &mut app,
            "View Source",
            Some(&shot("error")),
        );
        let (output, _) = frame(&mut app, vec![], None);
        text(&output, "local = 10");
        press(
            width,
            &mut frame,
            &mut app,
            "Close Source",
            Some(&shot("line")),
        );
        assert_eq!(app.state.selected(), Some(ID));
        reload(&mut app, FIXED);
        press(width, &mut frame, &mut app, "Step", None);
        assert_eq!(app.state.entity_position(ID).unwrap()[0], 12.);
        press(width, &mut frame, &mut app, "Stop", Some(&shot("fixed")));
        press(
            width,
            &mut frame,
            &mut app,
            "Errors (1)",
            Some(&shot("stopped")),
        );
    }
}

#[test]
fn model_and_material_errors_are_bounded_and_reset_on_the_next_play() {
    use xgc_world::{Material, MeshRenderer};
    let mut world = World::new();
    world.spawn((
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Material::default(),
    ));
    world.spawn((
        MeshRenderer {
            model: "lost.glb".into(),
        },
        Material {
            asset: "lost.mat".into(),
            ..Default::default()
        },
    ));
    let mut state = EditorState::new(world);
    state.play(Default::default()).unwrap();
    assert_eq!(state.play_log.entries.len(), 2);
    for ((step, issue), path) in state.play_log.entries.iter().zip(["lost.glb", "lost.mat"]) {
        assert_eq!(*step, 0);
        assert_eq!(issue.reference, path);
        assert!(issue.binding(&state).is_some());
    }
    state.stop();
    for _ in 0..260 {
        state.world.spawn((AudioSource {
            clip: "missing.wav".into(),
            ..Default::default()
        },));
    }
    state.play(Default::default()).unwrap();
    assert_eq!(state.play_log.entries.len(), 256);
    assert!(state
        .play_log
        .entries
        .iter()
        .all(|(_, issue)| issue.reference == "missing.wav"));
    state.stop();
    state.world = World::new();
    state.play(Default::default()).unwrap();
    assert!(state.play_log.entries.is_empty());
}

#[test]
fn independent_tabs_narrow_log_links_to_lua_and_can_resize_with_no_events() {
    let (_tmp, mut ui) = editor("function update(ctx)\n error('hook failed')\nend");
    ui.width = 1920;
    click(&mut ui, "Window");
    click(&mut ui, "Columns Layout");
    ui.frame(vec![]);
    let log = || egui::Id::new("columns-log");
    let height = |ui: &HierarchyUi<'_>| {
        egui::containers::panel::PanelState::load(&ui.ctx, log())
            .unwrap()
            .size()
            .y
    };
    let before = height(&ui);
    assert!(before > 220., "初始日志高度 {before}");
    let rect = egui::containers::panel::PanelState::load(&ui.ctx, log())
        .unwrap()
        .rect;
    let start = rect.center_top();
    let end = start - egui::vec2(0., 50.);
    ui.frame(vec![egui::Event::PointerMoved(start)]);
    ui.button(start, true);
    ui.frame(vec![egui::Event::PointerMoved(end)]);
    ui.frame(vec![egui::Event::PointerMoved(end)]);
    ui.button(end, false);
    assert!(height(&ui) > before + 35.);
    click(&mut ui, "Play");
    let now = Instant::now();
    for t in [0, 20] {
        ui.app
            .tick_play(&ui.ctx, now + std::time::Duration::from_millis(t), None);
    }
    assert!(ui.app.state.is_paused());
    let screen = ui.frame(vec![]);
    let gap = (text(&screen, "View Source").x - text(&screen, "Find Entity").x).abs();
    assert!(gap > 84., "两个操作的中心距离只有 {gap}");
    text(&screen, "Scripts/计数.lua   Line 2");
    click(&mut ui, "View Source");
    text(&ui.frame(vec![]), " error('hook failed')");
    click(&mut ui, "Close Source");
    click(&mut ui, "Find Entity");
    assert_eq!(ui.app.state.selected(), Some(ID));
}

#[test]
fn resident_panels_narrow_source_keeps_filter_and_entity() {
    let (_tmp, mut ui) = editor("function update(ctx)\n error('hook failed')\nend");
    super::projects::panels::arrange(&mut ui, "Play Log", "Right");
    click(&mut ui, "Play");
    let start = Instant::now();
    for t in [0, 20] {
        ui.app
            .tick_play(&ui.ctx, start + std::time::Duration::from_millis(t), None);
    }
    assert!(ui.app.state.is_paused());
    click(&mut ui, "Search logs");
    ui.frame(vec![egui::Event::Text("hook".into())]);
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "View Source").x > 740.);
    click(&mut ui, "View Source");
    let screen = ui.frame(vec![]);
    assert!(ui.app.prompt.is_none());
    assert!(text(&screen, " error('hook failed')").x > 740.);
    assert!(visible_text(&screen, "View Source").is_none());
    click(&mut ui, "Close Source");
    text(&ui.frame(vec![]), "hook");
    click(&mut ui, "Find Entity");
    assert_eq!(ui.app.state.selected(), Some(ID));
    assert!(ui.app.state.is_paused());
}
