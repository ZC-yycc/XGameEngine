//! 用同一份声明驱动 Inspector 和 MCP。编辑不应依赖 DLL 能否装载。

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use eframe::egui;
use serde_json::{json, Value as Json};
use xgc_agent::Mcp;
use xgc_base::{sha256, EntityId};
use xgc_reflect::{ComponentId, Value};
use xgc_store::{
    load_world, save_project, save_world, NativePluginDeclaration, ProjectContent, ProjectManifest,
    ProjectSession, SceneCatalog, PROJECT_FORMAT_VERSION,
};
use xgc_world::{ComponentData, EntityData, WorldData};

use super::{
    assert_mcp_world, click_toolbar, invoke, text_position, Inspector, INSTANCE_ID, MANIFEST,
    PROJECT_NEXT_ID, SCENE, SCENE_NEXT_ID,
};
use crate::EditorState;

const SPINNER: ComponentId = ComponentId(0x8000_0001);
const METADATA: &str = "behaviors.json";
const LIBRARY: &str = "behaviors.dll";
const SCHEMA: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/behaviors-plugin/plugin.json"
));
const AN_INVALID_LIBRARY: &[u8] = b"authoring does not require a loadable PE";

#[test]
fn registered_plugin_inspector_and_mcp_save_identical_scene_bytes_without_a_dll() {
    let dirs = Fixture::new();
    let editor = dirs.0.join("editor");
    let agent = dirs.0.join("agent");
    for root in [&editor, &agent] {
        write_project(root);
    }
    let editor_scene = editor.join(SCENE);
    let agent_scene = agent.join(SCENE);
    let original = fs::read(&editor_scene).unwrap();
    let files = plugin_sources(&editor);
    let mut ui = Inspector::new(EditorState::open(&editor).unwrap(), INSTANCE_ID);
    let mut mcp = Mcp::new();
    let loaded = invoke(&mut mcp, "world_load", json!({"path": agent_scene}));
    assert_eq!(loaded["next_entity_id"], PROJECT_NEXT_ID.to_string());
    let descriptor = invoke(&mut mcp, "engine_describe", Json::Null);
    let session = ProjectSession::open(&editor).unwrap();
    let expected = json!(session.project_components().registry().schema()).to_string();
    let expected: Json = serde_json::from_str(&expected).unwrap();
    assert!(
        descriptor["components"] == expected,
        "Inspector 和 MCP 的完整组件目录必须按同一 JSON 边界比较"
    );
    let types = descriptor["components"]["types"].as_array().unwrap();
    assert_eq!(
        types.len(),
        xgc_world::builtin_registry().schema().types.len() + 2
    );
    for name in ["behaviors.spinner", "behaviors.bobber"] {
        assert!(
            types.iter().any(|entry| entry["name"] == name),
            "缺少 {name}"
        );
    }
    let before = ui.app.state.world().world_data();
    assert_mcp_world(&mut mcp, &before, ui.app.state.world().state_hash());

    drag_speed(&mut ui, "75", 220.0);
    let speed = speed(&ui);
    assert_eq!(speed, Value::F64(720.0));
    let plan = invoke(
        &mut mcp,
        "edit_plan",
        json!({"commands": [{"SetField": {
            "entity": INSTANCE_ID, "component": SPINNER.0, "field": "speed", "value": speed,
        }}]}),
    );
    assert_eq!(plan["valid"], true, "{plan}");
    let receipt = invoke(
        &mut mcp,
        "edit_apply",
        json!({"plan_id": plan["plan_id"], "base_revision": before.revision}),
    );
    assert_eq!(receipt["revision"], before.revision + 1);
    let updated = ui.app.state.world().world_data();
    let updated_hash = ui.app.state.world().state_hash();
    assert_eq!(updated.revision, before.revision + 1);
    assert_mcp_world(&mut mcp, &updated, updated_hash);
    for scene in [&editor_scene, &agent_scene] {
        assert_eq!(fs::read(scene).unwrap(), original);
    }

    click_toolbar(&mut ui, "Play");
    assert!(ui.app.status.as_ref().unwrap().contains("native_plugins"));
    assert!(!ui.app.state.is_playing());
    assert_eq!(ui.app.state.world().world_data(), updated);
    click_toolbar(&mut ui, "Undo");
    assert_eq!(ui.app.state.world().world_data(), before);
    click_toolbar(&mut ui, "Redo");
    assert_eq!(ui.app.state.world().world_data(), updated);
    click_toolbar(&mut ui, "Save");
    assert!(!ui.app.state.is_dirty());
    invoke(&mut mcp, "world_save", json!({"path": agent_scene}));
    let saved = fs::read(&editor_scene).unwrap();
    assert_ne!(saved, original);
    assert_eq!(saved, fs::read(&agent_scene).unwrap());
    assert_eq!(load_world(&editor_scene).unwrap(), updated);
    assert_eq!(
        EditorState::open(&editor_scene)
            .unwrap()
            .world()
            .state_hash(),
        updated_hash
    );
    for root in [&editor, &agent] {
        assert_eq!(plugin_sources(root), files);
    }
}

#[test]
#[ignore = "使用原生 XGame 项目副本及真实 DLL，输出编辑证据和三档 GPU 面板"]
fn actual_xgame_plugin_inspector_evidence() {
    let root = PathBuf::from(std::env::var_os("XGC_EDITOR_PLUGIN_EVIDENCE").unwrap());
    let scene = root.join("editor/scenes/components.json");
    let spinner = EntityId::from_raw(8);
    let mut ui = Inspector::new(EditorState::open(&scene).unwrap(), spinner);
    let baseline = ui.app.state.world().world_data();
    let before_hash = ui.app.state.world().state_hash();
    let no_touch = fs::read(&scene).unwrap();
    assert_eq!(speed(&ui), Value::F64(75.0));
    drag_speed(&mut ui, "75", 12.0);
    let changed_speed = speed(&ui);
    assert_ne!(changed_speed, Value::F64(75.0));
    let changed = ui.app.state.world().world_data();
    let changed_hash = ui.app.state.world().state_hash();
    assert_ne!(changed_hash, before_hash);
    assert_eq!(changed.revision, baseline.revision + 1);
    assert_eq!(fs::read(&scene).unwrap(), no_touch);
    click_toolbar(&mut ui, "Play");
    assert!(ui.app.status.as_ref().unwrap().contains("native_plugins"));
    assert!(!ui.app.state.is_playing());
    click_toolbar(&mut ui, "Undo");
    assert_eq!(ui.app.state.world().world_data(), baseline);
    click_toolbar(&mut ui, "Redo");
    assert_eq!(ui.app.state.world().world_data(), changed);
    click_toolbar(&mut ui, "Save");
    assert!(!ui.app.state.is_dirty());
    assert_eq!(load_world(&scene).unwrap(), changed);
    fs::write(
        root.join("editor.json"),
        serde_json::to_vec_pretty(&json!({
            "before": format!("{before_hash:016x}"), "after": format!("{changed_hash:016x}"),
            "data": changed, "speed": changed_speed,
        }))
        .unwrap(),
    )
    .unwrap();
    crate::app::hierarchy_tests::plugin_panel_screenshots(&scene, &root, spinner);
}

fn drag_speed(ui: &mut Inspector, value: &str, dx: f32) {
    let output = ui.render(Vec::new());
    text_position(&output, "behaviors.spinner");
    text_position(&output, "speed (f32, °/s)");
    let start = text_position(&output, value);
    let end = start + egui::vec2(dx, 0.0);
    ui.pointer_button(start, true);
    ui.render(vec![egui::Event::PointerMoved(end)]);
    ui.pointer_button(end, false);
}

fn speed(ui: &Inspector) -> Value {
    ui.app
        .state
        .world()
        .get_field(ui.entity, SPINNER, "speed")
        .unwrap()
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("xgc-m6-inspector-mcp-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn plugin_sources(root: &Path) -> [Vec<u8>; 3] {
    [MANIFEST, METADATA, LIBRARY].map(|path| fs::read(root.join(path)).unwrap())
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in sha256(bytes).unwrap() {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

fn write_project(root: &Path) {
    let mut instance = EntityData::new(INSTANCE_ID);
    instance.components.push(ComponentData {
        component: SPINNER,
        fields: Vec::new(),
    });
    save_world(
        &root.join(SCENE),
        &WorldData {
            revision: 9,
            next_id: SCENE_NEXT_ID,
            entities: vec![instance],
            ..WorldData::default()
        },
    )
    .unwrap();
    fs::write(root.join(METADATA), SCHEMA).unwrap();
    fs::write(root.join(LIBRARY), AN_INVALID_LIBRARY).unwrap();
    save_project(
        &root.join(MANIFEST),
        &ProjectManifest {
            format_version: PROJECT_FORMAT_VERSION,
            game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
            native_plugins: vec![NativePluginDeclaration {
                metadata: METADATA.into(),
                library: LIBRARY.into(),
                metadata_sha256: hex_digest(SCHEMA),
                library_sha256: hex_digest(AN_INVALID_LIBRARY),
            }],
            next_entity_id: PROJECT_NEXT_ID,
            name: "只读组件目录".into(),
            scene_catalog: SceneCatalog::from_world_paths(SCENE, [SCENE]),
            content: ProjectContent {
                models: "Resources".into(),
                textures: "Resources".into(),
                audio: "Resources".into(),
                shaders: None,
                prefabs: "Prefabs".into(),
                scripts: "Scripts".into(),
            },
            search_paths: Vec::new(),
            input: None,
            render: Default::default(),
            quality: Default::default(),
            layers: Default::default(),
        },
    )
    .unwrap();
}
