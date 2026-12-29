//! 同一份原生项目驱动 Inspector 和 MCP，核对字段 Revert 的完整世界与磁盘结果。

use std::fs;
use std::path::{Path, PathBuf};

use eframe::egui;
use serde_json::{json, Value as Json};
use xgc_agent::Mcp;
use xgc_base::EntityId;
use xgc_reflect::{Component, Value};
use xgc_store::{
    load_world, save_prefab, save_project, save_world, PrefabDefinition, ProjectContent,
    ProjectManifest, SceneCatalog, PROJECT_FORMAT_VERSION,
};
use xgc_world::{AnimEvent, Animator, ComponentData, EntityData, Name, PrefabInstance, WorldData};

use super::{button_events, text_position, Inspector};
use crate::EditorState;

#[cfg(windows)]
mod project_plugins;

const SCENE: &str = "scenes/main.json";
const MANIFEST: &str = "project.xgc";
const PREFAB: &str = "Prefabs/step.prefab.json";
const META: &str = "Prefabs/step.prefab.json.meta";
const SOURCE_FILES: [&str; 3] = [MANIFEST, PREFAB, META];
const GUID: &str = "0123456789abcdef0123456789abcdef";
const SOURCE_ID: u64 = 4;
const INSTANCE_ID: EntityId = EntityId::from_raw(9_007_199_254_740_993);
const SCENE_NEXT_ID: u64 = INSTANCE_ID.raw() + 10;
const PROJECT_NEXT_ID: u64 = INSTANCE_ID.raw() + 100;
const FIELD: &str = "events[0].time";
const DRAFT_TIME: f32 = 0.25;
const SOURCE_TIME: f32 = 0.75;

#[test]
fn inspector_prefab_field_revert_matches_mcp_in_a_native_project() {
    let fixture = ProjectCopies::new();
    let editor_path = fixture.editor.join(SCENE);
    let mcp_path = fixture.mcp.join(SCENE);
    let original_scene = fs::read(&editor_path).unwrap();
    let source_files = read_source_files(&fixture.editor);
    let baseline = load_world(&editor_path).unwrap();
    fixture.assert_disk(&original_scene, &source_files);

    let mut inspector = Inspector::new(EditorState::open(&fixture.editor).unwrap(), INSTANCE_ID);
    let mut mcp = Mcp::new();
    let loaded = invoke(&mut mcp, "world_load", json!({"path": mcp_path}));
    assert_eq!(loaded["next_entity_id"], PROJECT_NEXT_ID.to_string());
    assert_eq!(inspector.app.state.world().world_data(), baseline);
    let baseline_hash = inspector.app.state.world().state_hash();
    assert_mcp_world(&mut mcp, &baseline, baseline_hash);

    let revert = inspector.open_event_time_revert_menu();
    let address = json!({"entity": INSTANCE_ID, "component": Animator::ID.0, "field": FIELD});
    let plan = invoke(&mut mcp, "edit_plan_prefab_field_revert", address);
    assert_eq!(plan["valid"], true, "{plan}");
    assert_eq!(plan["base_revision"], baseline.revision);
    assert_eq!(plan["commands"], 1);
    assert_eq!(
        plan["preview"],
        json!([{
            "kind": "set_field",
            "entity": INSTANCE_ID,
            "component": Animator::ID.0,
            "field": FIELD,
            "before": Value::F64(f64::from(DRAFT_TIME)),
            "after": Value::F64(f64::from(SOURCE_TIME)),
        }])
    );
    assert_eq!(inspector.app.state.world().world_data(), baseline);
    assert!(!inspector.app.state.is_dirty());
    assert!(!inspector.app.state.can_undo());
    assert_mcp_world(&mut mcp, &baseline, baseline_hash);
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null)["count"], 0);
    fixture.assert_disk(&original_scene, &source_files);

    inspector.click(revert);
    let receipt = invoke(
        &mut mcp,
        "edit_apply",
        json!({"plan_id": plan["plan_id"], "base_revision": baseline.revision}),
    );
    let mut applied = baseline.clone();
    applied.revision += 1;
    let instance = applied
        .entities
        .iter_mut()
        .find(|data| data.id == INSTANCE_ID)
        .unwrap();
    instance.revision = applied.revision;
    let animator = instance
        .components
        .iter_mut()
        .find(|data| data.component == Animator::ID)
        .unwrap();
    *animator = ComponentData::from_component(&event_animator("draft", SOURCE_TIME));
    assert_eq!(receipt["revision"], applied.revision);
    assert_eq!(receipt["inverse"].as_array().unwrap().len(), 1);
    assert_eq!(inspector.app.state.world().world_data(), applied);
    assert_eq!(inspector.events(), &[AnimEvent::new("draft", SOURCE_TIME)]);
    assert!(inspector.app.state.is_dirty());
    assert!(inspector.app.state.can_undo());
    // 事件作者数据不进运行时哈希。上面的全世界断言才覆盖这一处变化。
    let applied_hash = inspector.app.state.world().state_hash();
    assert_eq!(applied_hash, baseline_hash);
    assert_mcp_world(&mut mcp, &applied, applied_hash);
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null)["count"], 1);
    fixture.assert_disk(&original_scene, &source_files);

    click_toolbar(&mut inspector, "Save");
    let saved = invoke(&mut mcp, "world_save", json!({"path": mcp_path}));
    assert_eq!(saved["revision"], applied.revision);
    assert!(!inspector.app.state.is_dirty());
    assert_eq!(load_world(&editor_path).unwrap(), applied);
    let applied_scene = fs::read(&editor_path).unwrap();
    fixture.assert_disk(&applied_scene, &source_files);

    click_toolbar(&mut inspector, "Undo");
    let undo = invoke(&mut mcp, "edit_undo", Json::Null);
    // 本地历史恢复旧版本，MCP 的逆事务为同一份内容追加新版本。
    let mut undone = baseline.clone();
    undone.revision = applied.revision + 1;
    undone
        .entities
        .iter_mut()
        .find(|data| data.id == INSTANCE_ID)
        .unwrap()
        .revision = undone.revision;
    assert_eq!(undo["tx_id"], receipt["tx_id"]);
    assert_eq!(undo["revision"], undone.revision);
    assert_eq!(inspector.app.state.world().world_data(), baseline);
    assert!(!inspector.app.state.can_undo());
    assert!(inspector.app.state.is_dirty());
    let undone_hash = inspector.app.state.world().state_hash();
    assert_eq!(undone_hash, baseline_hash);
    assert_mcp_world(&mut mcp, &undone, undone_hash);
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null)["count"], 2);
    fixture.assert_disk(&applied_scene, &source_files);
}

fn click_toolbar(inspector: &mut Inspector, label: &str) {
    // 单独跑工具栏帧，保留生产的 Panel ID，又不改变 Inspector 的可见区域。
    let ctx = egui::Context::default();
    let mut frame = |events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::top("xgc-toolbar").show(ctx, |ui| inspector.app.toolbar(ui));
            },
        )
    };
    let at = text_position(&frame(Vec::new()), label);
    for pressed in [true, false] {
        frame(button_events(at, pressed));
    }
}

pub(super) fn invoke(mcp: &mut Mcp, name: &str, arguments: Json) -> Json {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    });
    let response = mcp.handle_line(&request.to_string()).expect("MCP 应答");
    let response: Json = serde_json::from_str(&response).unwrap();
    let result = &response["result"];
    assert_eq!(result["isError"], false, "{name}: {response}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

pub(super) fn assert_mcp_world(mcp: &mut Mcp, world: &WorldData, hash: u64) {
    let mut snapshot = invoke(mcp, "world_snapshot", Json::Null);
    assert_eq!(snapshot["revision"], world.revision);
    let data: WorldData = serde_json::from_value(snapshot["data"].take()).unwrap();
    assert_eq!(&data, world);
    let digest = invoke(mcp, "world_digest", Json::Null);
    assert_eq!(digest["revision"], world.revision);
    assert_eq!(digest["entities"], world.entities.len());
    assert_eq!(digest["state_hash"], format!("{hash:016x}"));
}

struct ProjectCopies {
    root: PathBuf,
    editor: PathBuf,
    mcp: PathBuf,
}

impl ProjectCopies {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("xgc-m3-project-parity-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let fixture = Self {
            editor: root.join("editor"),
            mcp: root.join("mcp"),
            root,
        };
        write_project(&fixture.editor);
        for file in [SCENE].into_iter().chain(SOURCE_FILES) {
            let copy = fixture.mcp.join(file);
            fs::create_dir_all(copy.parent().unwrap()).unwrap();
            fs::copy(fixture.editor.join(file), copy).unwrap();
        }
        fixture
    }

    fn assert_disk(&self, scene: &[u8], sources: &[Vec<u8>; 3]) {
        for root in [&self.editor, &self.mcp] {
            assert_eq!(
                fs::read(root.join(SCENE)).unwrap().as_slice(),
                scene,
                "{root:?}"
            );
            assert_eq!(&read_source_files(root), sources, "{root:?}");
        }
    }
}

impl Drop for ProjectCopies {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn read_source_files(root: &Path) -> [Vec<u8>; 3] {
    SOURCE_FILES.map(|file| fs::read(root.join(file)).unwrap())
}

fn event_animator(name: &str, time: f32) -> Animator {
    Animator {
        events: vec![AnimEvent::new(name, time)],
        ..Animator::default()
    }
}

fn write_project(root: &Path) {
    let mut source = EntityData::new(EntityId::from_raw(SOURCE_ID));
    source
        .components
        .push(ComponentData::from_component(&event_animator(
            "source",
            SOURCE_TIME,
        )));
    save_prefab(
        &root.join(PREFAB),
        &PrefabDefinition::Flat {
            world: WorldData {
                next_id: SOURCE_ID + 1,
                entities: vec![source],
                ..WorldData::default()
            },
        },
    )
    .unwrap();
    fs::write(root.join(META), format!(r#"(guid: "{GUID}")"#)).unwrap();

    let mut instance = EntityData {
        id: INSTANCE_ID,
        revision: 7,
        components: vec![
            ComponentData::from_component(&event_animator("draft", DRAFT_TIME)),
            ComponentData::from_component(&PrefabInstance {
                source: format!("guid://{GUID}"),
                source_id: SOURCE_ID,
                root: true,
            }),
        ],
    };
    instance.components.sort_by_key(|data| data.component.0);
    let mut scene = WorldData {
        revision: 9,
        next_id: SCENE_NEXT_ID,
        entities: vec![
            EntityData {
                id: EntityId::from_raw(1),
                revision: 3,
                components: vec![ComponentData::from_component(&Name {
                    value: "其他实体".into(),
                })],
            },
            instance,
        ],
        ..WorldData::default()
    };
    scene.environment.ambient = [0.125, 0.25, 0.375];
    save_world(&root.join(SCENE), &scene).unwrap();
    save_project(
        &root.join(MANIFEST),
        &ProjectManifest {
            format_version: PROJECT_FORMAT_VERSION,
            game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
            native_plugins: Vec::new(),
            next_entity_id: PROJECT_NEXT_ID,
            name: "Inspector 与 MCP 字段还原".into(),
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
