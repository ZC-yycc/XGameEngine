//! 项目组件可经 MCP 编辑，但静态声明不是原生行为的执行许可。

#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value as Json};
use xgc_agent::Mcp;
use xgc_base::{scene_catalog::SceneCatalog, sha256, EntityId};
use xgc_store::{
    load_project, save_prefab, save_project, save_world, NativePluginDeclaration, PrefabDefinition,
    ProjectContent, ProjectManifest, PROJECT_FORMAT_VERSION,
};
use xgc_world::{
    Command, ComponentData, ComponentId, EntityData, PrefabInstance, Value, WorldData,
};

const SPINNER: ComponentId = ComponentId(0x8000_0001);
const BOBBER: ComponentId = ComponentId(0x8000_0002);
const SPEED: &str = "behaviors.spinner:speed";
const AMPLITUDE: &str = "behaviors.bobber:amplitude";
const HZ: &str = "behaviors.bobber:hz";
const ACTOR: u64 = 9_007_199_254_740_993;
const NEXT_ID: u64 = ACTOR + 4;
const SCENE: &str = "Scenes/main.json";
const PREFAB: &str = "Prefabs/actor.prefab.json";
const METADATA: &[u8] = include_bytes!("../../../examples/behaviors-plugin/plugin.json");
const LIBRARY: &[u8] = b"not a PE image";

#[test]
fn declared_components_are_editable_through_mcp() {
    let project = Project::new(true);
    let mut author = Mcp::new();
    let mut stale = Mcp::new();
    let registered = project.path(SCENE);
    let loaded = invoke(&mut author, "world_load", json!({"path": registered}));
    assert_eq!(
        loaded,
        json!({"revision": 3, "entities": 2, "next_entity_id": NEXT_ID.to_string()})
    );
    invoke(&mut stale, "world_load", json!({"path": registered}));

    let schema = invoke(&mut author, "engine_describe", Json::Null);
    let spinner = component_schema(&schema, "behaviors.spinner");
    assert_eq!(spinner["id"], SPINNER.0);
    assert_eq!(spinner["fields"][0]["name"], "speed");
    assert_eq!(spinner["fields"][0]["default"], json!(Value::F64(75.0)));
    assert_eq!(spinner["fields"][0]["unit"], "°/s");
    let bobber = component_schema(&schema, "behaviors.bobber");
    assert_eq!(bobber["id"], BOBBER.0);
    assert_eq!(bobber["fields"][0]["name"], "amplitude");
    assert_eq!(bobber["fields"][1]["name"], "hz");
    assert_eq!(bobber["fields"][1]["default"], json!(Value::F64(0.5)));
    let columns = projected(&mut author);
    assert_eq!(
        columns["columns"][1],
        json!({"name": SPEED, "type": "f32", "default_rows": [[0, 1]]})
    );
    assert_eq!(columns["columns"][3]["default_rows"], json!([[0, 1]]));
    assert_eq!(columns["rows"], json!([[ACTOR.to_string(), null, 1.25]]));
    assert_eq!(
        invoke(&mut author, "world_validate", Json::Null)["valid"],
        true
    );

    let plan = speed_plan(&mut author, -0.0);
    assert_eq!(plan["preview"][0]["entity"], ACTOR.to_string());
    assert_eq!(plan["preview"][0]["before"], json!(Value::F64(75.0)));
    let applied = invoke(
        &mut author,
        "edit_apply",
        json!({"plan_id": plan["plan_id"]}),
    );
    assert_eq!(applied["revision"], 4);
    assert_eq!(
        projected(&mut author)["rows"][0][1]
            .as_f64()
            .unwrap()
            .to_bits(),
        (-0.0_f64).to_bits()
    );
    let undone = invoke(&mut author, "edit_undo", Json::Null);
    assert_eq!(undone["tx_id"], applied["tx_id"]);
    assert_eq!(projected(&mut author), columns_with_revision(columns, 5));

    let prefab_bytes = fs::read(project.path(PREFAB)).unwrap();
    let revert = invoke(
        &mut author,
        "edit_plan_prefab_field_revert",
        json!({
            "entity": ACTOR.to_string(), "component": BOBBER.0, "field": "amplitude"
        }),
    );
    assert_eq!(revert["commands"], 1);
    assert_eq!(revert["preview"][0]["before"], json!(Value::F64(1.25)));
    let after: Value = serde_json::from_value(revert["preview"][0]["after"].clone()).unwrap();
    let Value::F64(amplitude) = after else {
        panic!("幅度必须是浮点值：{after:?}");
    };
    assert_eq!(amplitude as f32, 0.6_f32);
    invoke(
        &mut author,
        "edit_apply",
        json!({"plan_id": revert["plan_id"]}),
    );
    let final_plan = speed_plan(&mut author, -0.0);
    invoke(
        &mut author,
        "edit_apply",
        json!({"plan_id": final_plan["plan_id"]}),
    );
    let draft = invoke(&mut author, "world_snapshot", Json::Null);
    let replay = invoke(&mut author, "engine_replay", Json::Null);
    assert_eq!(replay["records"], 4);
    assert_eq!(invoke(&mut author, "world_snapshot", Json::Null), draft);

    invoke(&mut author, "world_save", json!({"path": registered}));
    let saved = fs::read(&registered).unwrap();
    reject(
        &mut stale,
        "world_save",
        json!({"path": registered}),
        "场景已被外部修改",
    );
    assert_eq!(fs::read(&registered).unwrap(), saved);
    assert_eq!(fs::read(project.path(PREFAB)).unwrap(), prefab_bytes);
    assert_eq!(
        fs::read(project.path("Plugins/behaviors.dll")).unwrap(),
        LIBRARY
    );
    assert_eq!(
        load_project(&project.path("project.xgc"))
            .unwrap()
            .next_entity_id,
        NEXT_ID
    );
    invoke(&mut stale, "world_load", json!({"path": registered}));
    assert_eq!(invoke(&mut stale, "world_snapshot", Json::Null), draft);
    let saved_projection = projected(&mut stale);
    assert_eq!(
        saved_projection["columns"][2]["default_rows"],
        json!([[0, 1]])
    );
    assert_eq!(
        saved_projection["rows"][0][1].as_f64().unwrap().to_bits(),
        (-0.0_f64).to_bits()
    );
}

#[test]
fn declared_edit_world_replacement_is_atomic() {
    let project = Project::new(true);
    let other = Project::new(false);
    let registered = project.path(SCENE);
    let mut mcp = Mcp::new();
    let builtin = invoke(&mut mcp, "engine_describe", Json::Null)["components"].clone();
    invoke(&mut mcp, "world_load", json!({"path": registered}));
    let plan = speed_plan(&mut mcp, 120.25);
    let params = json!({"plan_id": plan["plan_id"], "idempotency_key": "speed"});
    let applied = invoke(&mut mcp, "edit_apply", params.clone());
    let pending = speed_plan(&mut mcp, 180.5);
    let before = invoke(&mut mcp, "world_snapshot", Json::Null);
    let description = invoke(&mut mcp, "engine_describe", Json::Null);
    let history = invoke(&mut mcp, "engine_history", Json::Null);
    let cursor = invoke(&mut mcp, "world_query", json!({"limit": 1}))["next_cursor"].clone();
    assert!(cursor.is_string());

    let mut unknown = before["data"].clone();
    unknown["entities"][1]["components"] = json!([{"component": 0x8000_0042_u32, "fields": []}]);
    reject(
        &mut mcp,
        "world_restore",
        json!({"data": unknown}),
        "组件未注册",
    );
    // 目标项目没有声明这些列，不能沿用当前目录来打开它的场景。
    let data: WorldData = serde_json::from_value(before["data"].clone()).unwrap();
    save_world(&other.path(SCENE), &data).unwrap();
    reject(
        &mut mcp,
        "world_load",
        json!({"path": other.path(SCENE)}),
        "组件未注册",
    );

    assert_eq!(invoke(&mut mcp, "world_snapshot", Json::Null), before);
    assert_eq!(invoke(&mut mcp, "engine_describe", Json::Null), description);
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null), history);
    let page = invoke(&mut mcp, "world_query", json!({"cursor": cursor}));
    assert_eq!(page["entities"][0]["id"], (ACTOR + 1).to_string());
    assert_eq!(invoke(&mut mcp, "edit_apply", params), applied);
    invoke(&mut mcp, "world_save", json!({"path": registered}));
    let saved = fs::read(&registered).unwrap();
    let fresh_applied = invoke(
        &mut mcp,
        "edit_apply",
        json!({"plan_id": pending["plan_id"]}),
    );
    let draft = invoke(&mut mcp, "world_snapshot", Json::Null);
    let fresh_pending = speed_plan(&mut mcp, 240.75);
    let cursor = invoke(&mut mcp, "world_query", json!({"limit": 1}))["next_cursor"].clone();

    // 成功恢复使用同一目录，但快照没有原场景的 CAS 基准，即使 revision 相同也要换代。
    invoke(&mut mcp, "world_restore", json!({"data": draft["data"]}));
    assert_eq!(invoke(&mut mcp, "world_snapshot", Json::Null), draft);
    assert_eq!(
        invoke(&mut mcp, "engine_describe", Json::Null)["components"],
        description["components"]
    );
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null)["count"], 0);
    reject(
        &mut mcp,
        "world_query",
        json!({"cursor": cursor}),
        "cursor 已失效",
    );
    reject(
        &mut mcp,
        "edit_apply",
        json!({"plan_id": fresh_pending["plan_id"]}),
        "未知 plan_id",
    );
    reject(
        &mut mcp,
        "edit_revert",
        json!({"tx_id": fresh_applied["tx_id"]}),
        "未知 tx_id",
    );
    reject(
        &mut mcp,
        "world_save",
        json!({"path": registered}),
        "已登记场景",
    );
    assert_eq!(fs::read(&registered).unwrap(), saved);
    invoke(
        &mut mcp,
        "world_save",
        json!({"path": project.path("draft.json")}),
    );

    let ordinary = other.path("standalone.json");
    save_world(&ordinary, &scene_data(false)).unwrap();
    let plan = speed_plan(&mut mcp, 300.5);
    invoke(&mut mcp, "edit_apply", json!({"plan_id": plan["plan_id"]}));
    let loaded = invoke(&mut mcp, "world_load", json!({"path": ordinary}));
    assert!(loaded.get("next_entity_id").is_none());
    assert_eq!(
        invoke(&mut mcp, "engine_describe", Json::Null)["components"],
        builtin
    );
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null)["count"], 0);
    reject(
        &mut mcp,
        "world_restore",
        json!({"data": draft["data"]}),
        "组件未注册",
    );
}

#[test]
fn declared_components_do_not_authorize_preview_even_after_detaching() {
    let project = Project::new(true);
    let plain = Project::new(false);
    let mut mcp = Mcp::new();
    invoke(&mut mcp, "world_load", json!({"path": plain.path(SCENE)}));
    let trace = invoke(
        &mut mcp,
        "sim_run",
        json!({
            "frames": 1, "project": plain.path("project.xgc"), "record": true
        }),
    );
    let replay_args = json!({"trace_id": trace["trace_id"]});
    // 显式预览项目仍要单独拒绝，即使当前场景属于普通项目。
    reject(
        &mut mcp,
        "sim_run",
        json!({"frames": 1, "project": project.0}),
        "native_plugins",
    );
    invoke(&mut mcp, "world_load", json!({"path": project.path(SCENE)}));
    for args in [
        json!({"frames": 1, "record": true}),
        json!({"frames": 1, "project": project.0, "record": true}),
        json!({"frames": 1, "project": plain.0, "record": true}),
    ] {
        reject(&mut mcp, "sim_run", args, "native_plugins");
    }
    assert_eq!(
        invoke(&mut mcp, "sim_replay", replay_args.clone())["matched"],
        true
    );

    // 特意恢复没有插件实体的快照，证明拒绝来自沿用的目录，不是预览碰巧构造实体失败。
    invoke(
        &mut mcp,
        "world_restore",
        json!({"data": scene_data(false)}),
    );
    let schema = invoke(&mut mcp, "engine_describe", Json::Null);
    assert_eq!(
        component_schema(&schema, "behaviors.spinner")["id"],
        SPINNER.0
    );
    for args in [
        json!({"frames": 1, "record": true}),
        json!({"frames": 1, "project": plain.0, "record": true}),
    ] {
        reject(&mut mcp, "sim_run", args, "native_plugins");
    }
    assert_eq!(invoke(&mut mcp, "sim_replay", replay_args)["matched"], true);
    invoke(&mut mcp, "world_load", json!({"path": plain.path(SCENE)}));
    assert_eq!(
        invoke(&mut mcp, "sim_run", json!({"frames": 1}))["frames_run"],
        1
    );
}

fn call(mcp: &mut Mcp, name: &str, arguments: Json) -> Json {
    let request = json!({
        "jsonrpc": "2.0", "id": 33, "method": "tools/call", "params": {"name": name, "arguments": arguments}
    });
    let line = mcp.handle_line(&request.to_string()).unwrap();
    let response: Json = serde_json::from_str(&line).unwrap();
    assert_eq!(response["jsonrpc"], "2.0", "{response}");
    assert_eq!(response["id"], 33, "{response}");
    assert!(response.get("error").is_none(), "{name}: {response}");
    assert_eq!(
        response["result"]["content"][0]["type"], "text",
        "{name}: {response}"
    );
    response["result"].clone()
}

fn invoke(mcp: &mut Mcp, name: &str, arguments: Json) -> Json {
    let result = call(mcp, name, arguments);
    assert_eq!(result["isError"], false, "{name}: {result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn reject(mcp: &mut Mcp, name: &str, arguments: Json, expected: &str) {
    let result = call(mcp, name, arguments);
    assert_eq!(result["isError"], true, "{name}: {result}");
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains(expected),
        "{name}: {result}"
    );
}

fn component_schema<'a>(schema: &'a Json, name: &str) -> &'a Json {
    schema["components"]["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|component| component["name"] == name)
        .unwrap()
}

fn projected(mcp: &mut Mcp) -> Json {
    invoke(
        mcp,
        "world_query",
        json!({
            "component": "behaviors.spinner", "format": "columns",
            "include_defaults": false, "select": [SPEED, AMPLITUDE, HZ]
        }),
    )
}

fn columns_with_revision(mut columns: Json, revision: u64) -> Json {
    columns["revision"] = json!(revision);
    columns
}

fn speed_plan(mcp: &mut Mcp, value: f64) -> Json {
    let plan = invoke(
        mcp,
        "edit_plan",
        json!({"commands": [Command::SetField {
            entity: EntityId::from_raw(ACTOR), component: SPINNER, field: "speed".into(), value: Value::F64(value)
        }]}),
    );
    assert_eq!(plan["valid"], true, "{plan}");
    plan
}

fn scene_data(plugins: bool) -> WorldData {
    let mut actor = EntityData::new(EntityId::from_raw(ACTOR));
    if plugins {
        actor.components = vec![
            ComponentData {
                component: SPINNER,
                fields: Vec::new(),
            },
            ComponentData {
                component: BOBBER,
                fields: vec![("amplitude".into(), Value::F64(1.25))],
            },
            ComponentData::from_component(&PrefabInstance {
                source: PREFAB.into(),
                source_id: 1,
                root: true,
            }),
        ];
    }
    WorldData {
        revision: 3,
        next_id: NEXT_ID,
        entities: vec![actor, EntityData::new(EntityId::from_raw(ACTOR + 1))],
        ..WorldData::default()
    }
}

struct Project(PathBuf);

impl Project {
    fn new(plugins: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let fixture = Self(std::env::temp_dir().join(format!(
            "xgc-mcp-project-components-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        save_world(&fixture.path(SCENE), &scene_data(plugins)).unwrap();
        let mut native_plugins = Vec::new();
        if plugins {
            fs::create_dir(fixture.path("Plugins")).unwrap();
            let declaration = NativePluginDeclaration {
                metadata: "Plugins/behaviors.json".into(),
                library: "Plugins/behaviors.dll".into(),
                metadata_sha256: hex_digest(METADATA),
                library_sha256: hex_digest(LIBRARY),
            };
            fs::write(fixture.path(&declaration.metadata), METADATA).unwrap();
            fs::write(fixture.path(&declaration.library), LIBRARY).unwrap();
            native_plugins.push(declaration);
            let mut source = EntityData::new(EntityId::from_raw(1));
            source.components.push(ComponentData {
                component: BOBBER,
                fields: Vec::new(),
            });
            save_prefab(
                &fixture.path(PREFAB),
                &PrefabDefinition::Flat {
                    world: WorldData {
                        next_id: 2,
                        entities: vec![source],
                        ..WorldData::default()
                    },
                },
            )
            .unwrap();
        }
        save_project(
            &fixture.path("project.xgc"),
            &ProjectManifest {
                format_version: PROJECT_FORMAT_VERSION,
                game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
                native_plugins,
                next_entity_id: NEXT_ID,
                name: "Agent 行为组件".into(),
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
        fixture
    }

    fn path(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.0.join(relative)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    sha256(bytes)
        .unwrap()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
