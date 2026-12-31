//! 用同源工程对照属性事务与 MCP 的预览、世界、历史和磁盘结果。

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value as Json};
use xgc_agent::Mcp;
use xgc_base::EntityId;
use xgc_reflect::{Component, Value};
use xgc_store::{
    load_world, save_prefab, save_project, save_world, PrefabDefinition, ProjectContent,
    ProjectManifest, SceneCatalog, PROJECT_FORMAT_VERSION,
};
use xgc_world::{AnimEvent, Animator, ComponentData, EntityData, Name, PrefabInstance, WorldData};

use super::Details;
use crate::scratch::Scratch;
use crate::{
    fixtures::project::{INSTANCE_ID, MANIFEST, PROJECT_NEXT_ID, SCENE, SCENE_NEXT_ID},
    EditorState,
};

const PREFAB: &str = "Prefabs/step.prefab.json";
const META: &str = "Prefabs/step.prefab.json.meta";
const SOURCE_FILES: [&str; 3] = [MANIFEST, PREFAB, META];
const GUID: &str = "0123456789abcdef0123456789abcdef";
const SOURCE_ID: u64 = 4;
const FIELD: &str = "events[0].time";
const DRAFT_TIME: f32 = 0.25;
const SOURCE_TIME: f32 = 0.75;

#[test]
fn nested_prefab_field_revert_matches_mcp_in_a_native_project() {
    let fixture = ProjectCopies::new();
    let editor_path = fixture.editor.join(SCENE);
    let mcp_path = fixture.mcp.join(SCENE);
    let original_scene = fs::read(&editor_path).unwrap();
    let source_files = read_source_files(&fixture.editor);
    let baseline = load_world(&editor_path).unwrap();
    fixture.assert_disk(&original_scene, &source_files);

    let mut state = EditorState::open(&fixture.editor).unwrap();
    state.select(Some(INSTANCE_ID));
    let mut mcp = Mcp::new();
    let loaded = invoke(&mut mcp, "world_load", json!({"path": mcp_path}));
    assert_eq!(loaded["next_entity_id"], PROJECT_NEXT_ID.to_string());
    assert_eq!(state.world().world_data(), baseline);
    let baseline_hash = state.world().state_hash();
    assert_mcp_world(&mut mcp, &baseline, baseline_hash);

    let revert = preview(&state);
    let (_, local) = revert.source.as_ref().unwrap().as_ref().unwrap();
    assert!(local.is_valid());
    assert_eq!(local.base_revision, baseline.revision);
    assert_eq!(
        local.commands,
        [xgc_world::Command::SetField {
            entity: INSTANCE_ID,
            component: Animator::ID,
            field: FIELD.into(),
            value: Value::F64(f64::from(SOURCE_TIME)),
        }]
    );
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
    assert_eq!(state.world().world_data(), baseline);
    assert!(!state.is_dirty());
    assert!(!state.can_undo());
    assert_mcp_world(&mut mcp, &baseline, baseline_hash);
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null)["count"], 0);
    fixture.assert_disk(&original_scene, &source_files);

    revert.apply(&mut state).unwrap();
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
    assert_eq!(state.world().world_data(), applied);
    assert_eq!(
        state
            .world()
            .get::<Animator>(state.world().key(INSTANCE_ID).unwrap())
            .unwrap()
            .events
            .as_slice(),
        &[AnimEvent::new("draft", SOURCE_TIME)]
    );
    assert!(state.is_dirty());
    assert!(state.can_undo());
    // 事件作者数据不进运行时哈希。上面的全世界断言才覆盖这一处变化。
    let applied_hash = state.world().state_hash();
    assert_eq!(applied_hash, baseline_hash);
    assert_mcp_world(&mut mcp, &applied, applied_hash);
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null)["count"], 1);
    fixture.assert_disk(&original_scene, &source_files);

    state.save().unwrap();
    let saved = invoke(&mut mcp, "world_save", json!({"path": mcp_path}));
    assert_eq!(saved["revision"], applied.revision);
    assert!(!state.is_dirty());
    assert_eq!(load_world(&editor_path).unwrap(), applied);
    let applied_scene = fs::read(&editor_path).unwrap();
    fixture.assert_disk(&applied_scene, &source_files);

    assert!(state.undo().unwrap());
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
    assert_eq!(state.world().world_data(), baseline);
    assert!(!state.can_undo());
    assert!(state.is_dirty());
    let undone_hash = state.world().state_hash();
    assert_eq!(undone_hash, baseline_hash);
    assert_mcp_world(&mut mcp, &undone, undone_hash);
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null)["count"], 2);
    fixture.assert_disk(&applied_scene, &source_files);
}

fn preview(state: &EditorState) -> Details {
    Details::open(state, INSTANCE_ID, Animator::ID.0, FIELD.into(), true)
}

#[test]
fn nested_prefab_revert_rejects_changed_source_without_touching_the_draft() {
    let fixture = ProjectCopies::new();
    let mut state = EditorState::open(&fixture.editor).unwrap();
    state.select(Some(INSTANCE_ID));
    let draft = state.world().world_data();
    let scene = fs::read(fixture.editor.join(SCENE)).unwrap();
    let old = preview(&state);
    assert!(old.source.as_ref().unwrap().is_ok());
    // 来源资产被另一次写回修改，工程和选中项的修订号仍与预览时相同。
    write_prefab(&fixture.editor, 0.5);
    let changed = read_source_files(&fixture.editor);
    assert!(!old.is_stale(&state));
    assert!(old.apply(&mut state).is_err());
    assert_eq!(state.world().world_data(), draft);
    assert!(!state.is_dirty() && !state.can_undo() && !state.can_redo());
    assert_eq!(fs::read(fixture.editor.join(SCENE)).unwrap(), scene);
    assert_eq!(read_source_files(&fixture.editor), changed);

    preview(&state).apply(&mut state).unwrap();
    assert_eq!(
        state.world().get_field(INSTANCE_ID, Animator::ID, FIELD),
        Some(Value::F64(0.5))
    );
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), draft);
}

fn invoke(mcp: &mut Mcp, name: &str, arguments: Json) -> Json {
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

fn assert_mcp_world(mcp: &mut Mcp, world: &WorldData, hash: u64) {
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
    _scratch: Scratch,
    editor: PathBuf,
    mcp: PathBuf,
}

impl ProjectCopies {
    fn new() -> Self {
        let scratch = Scratch::new();
        let fixture = Self {
            editor: scratch.0.join("editor"),
            mcp: scratch.0.join("mcp"),
            _scratch: scratch,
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

fn read_source_files(root: &Path) -> [Vec<u8>; 3] {
    SOURCE_FILES.map(|file| fs::read(root.join(file)).unwrap())
}

fn event_animator(name: &str, time: f32) -> Animator {
    Animator {
        events: vec![AnimEvent::new(name, time)],
        ..Animator::default()
    }
}

fn write_prefab(root: &Path, time: f32) {
    let mut source = EntityData::new(EntityId::from_raw(SOURCE_ID));
    source
        .components
        .push(ComponentData::from_component(&event_animator(
            "source", time,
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
}

fn write_project(root: &Path) {
    write_prefab(root, SOURCE_TIME);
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
            name: "属性与 MCP 字段还原".into(),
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

#[cfg(windows)]
#[test]
fn registered_plugin_field_and_mcp_save_identical_scene_bytes_without_a_dll() {
    use super::{Change, FieldTransaction};
    use crate::fixtures::plugins::{plugin_sources, write_project, SPINNER};
    use xgc_store::ProjectSession;
    let dirs = Scratch::new();
    let editor = dirs.0.join("editor");
    let agent = dirs.0.join("agent");
    for root in [&editor, &agent] {
        write_project(root);
    }
    let editor_scene = editor.join(SCENE);
    let agent_scene = agent.join(SCENE);
    let original = fs::read(&editor_scene).unwrap();
    let files = plugin_sources(&editor);
    let mut state = EditorState::open(&editor).unwrap();
    state.select(Some(INSTANCE_ID));
    let mut mcp = Mcp::new();
    let loaded = invoke(&mut mcp, "world_load", json!({"path": agent_scene}));
    assert_eq!(loaded["next_entity_id"], PROJECT_NEXT_ID.to_string());
    let descriptor = invoke(&mut mcp, "engine_describe", Json::Null);
    let session = ProjectSession::open(&editor).unwrap();
    let expected = json!(session.project_components().registry().schema()).to_string();
    let expected: Json = serde_json::from_str(&expected).unwrap();
    assert!(
        descriptor["components"] == expected,
        "属性编辑与 MCP 的完整组件目录必须按同一 JSON 边界比较"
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
    let before = state.world().world_data();
    assert_mcp_world(&mut mcp, &before, state.world().state_hash());

    let mut field = FieldTransaction::begin(&state, Some(INSTANCE_ID), SPINNER.0, "speed".into());
    let change = || Change::Adjust(Value::F64(720.0));
    assert_eq!(field.commit(&mut state, change()).unwrap(), 1);
    assert_eq!(field.commit(&mut state, change()).unwrap(), 0);
    let speed = state
        .world()
        .get_field(INSTANCE_ID, SPINNER, "speed")
        .unwrap();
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
    let updated = state.world().world_data();
    let updated_hash = state.world().state_hash();
    assert_eq!(updated.revision, before.revision + 1);
    assert_mcp_world(&mut mcp, &updated, updated_hash);
    for scene in [&editor_scene, &agent_scene] {
        assert_eq!(fs::read(scene).unwrap(), original);
    }

    let denied = state.play(Default::default()).unwrap_err();
    assert!(denied.contains("native_plugins"), "{denied}");
    assert!(!state.is_playing());
    assert_eq!(state.world().world_data(), updated);
    assert!(state.undo().unwrap());
    assert!(!state.can_undo());
    assert_eq!(state.world().world_data(), before);
    assert!(state.redo().unwrap());
    assert_eq!(state.world().world_data(), updated);
    state.save().unwrap();
    assert!(!state.is_dirty());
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
