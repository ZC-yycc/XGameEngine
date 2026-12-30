//! MCP 适配器：initialize / tools/list / tools/call 的线协议。

use serde_json::{json, Value as Json};
use xgc_agent::Mcp;

fn call(mcp: &mut Mcp, method: &str, params: Json) -> Json {
    let request = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});
    let response = mcp
        .handle_line(&request.to_string())
        .expect("请求应当有响应");
    serde_json::from_str(&response).unwrap()
}

fn invoke(mcp: &mut Mcp, name: &str, arguments: Json) -> Json {
    let response = call(
        mcp,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    );
    let result = &response["result"];
    assert_eq!(result["isError"], false, "{response}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn reflected_method_requires_permission_and_an_explicit_apply() {
    use xgc_base::EntityId;
    use xgc_world::{ComponentData, EntityData, Transform, Value, WorldData};
    let mut mcp = Mcp::new();
    let mut entity = EntityData::new(EntityId::from_raw(0));
    entity
        .components
        .push(ComponentData::from_component(&Transform::default()));
    invoke(
        &mut mcp,
        "world_restore",
        json!({"data":WorldData{entities:vec![entity],next_id:1,..WorldData::default()}}),
    );
    let request = |name: &str, args: Vec<Value>| json!({"commands":[],"invoke":{"entity":"0","component":"core.transform","method":name,"args":args}});
    let delta = Value::Vec3([1., 2., 3.]);
    let before = invoke(&mut mcp, "world_snapshot", Json::Null);
    let plan = invoke(
        &mut mcp,
        "edit_plan",
        request("translate", vec![delta.clone()]),
    );
    assert_eq!(plan["commands"], 1);
    assert_eq!(invoke(&mut mcp, "world_snapshot", Json::Null), before);
    invoke(&mut mcp, "edit_apply", json!({"plan_id":plan["plan_id"]}));
    let read = invoke(&mut mcp, "edit_plan", request("local_position", vec![]));
    assert_eq!(read["result"], json!(delta));
    assert!(read["plan_id"].is_null());
    let denied = call(
        &mut mcp,
        "tools/call",
        json!({"name":"edit_plan","arguments":request("reset_local",vec![])}),
    );
    assert_eq!(denied["result"]["isError"], true);
}

#[test]
fn prefab_field_revert_previews_applies_and_undoes_a_default_value() {
    use xgc_base::EntityId;
    use xgc_store::{save_prefab, PrefabDefinition};
    use xgc_world::{
        Component, ComponentData, EntityData, PhysicsBody, PrefabInstance, Value, WorldData,
    };

    let directory = std::env::temp_dir();
    let path = directory.join(format!(
        "xgc-mcp-field-revert-{}.prefab.json",
        std::process::id()
    ));
    let source_id = EntityId::from_raw(4);
    let scene_id = EntityId::from_raw(10);
    let mut source = EntityData::new(source_id);
    source.components.push(ComponentData {
        component: PhysicsBody::ID,
        fields: Vec::new(),
    });
    save_prefab(
        &path,
        &PrefabDefinition::Flat {
            world: WorldData {
                entities: vec![source],
                ..WorldData::default()
            },
        },
    )
    .unwrap();
    let _remove = RemovePrefab(path.clone());
    let mut instance = EntityData::new(scene_id);
    instance.components = vec![
        ComponentData::from_component(&PrefabInstance {
            source: path.to_str().unwrap().to_owned(),
            source_id: source_id.raw(),
            root: true,
        }),
        ComponentData::from_component(&PhysicsBody {
            friction: 0.75,
            mass: 3.0,
            ..PhysicsBody::default()
        }),
    ];
    let mut mcp = Mcp::new();
    invoke(
        &mut mcp,
        "world_restore",
        json!({"data": WorldData {
            revision: 8,
            next_id: 11,
            entities: vec![instance],
            ..WorldData::default()
        }}),
    );
    let draft = invoke(&mut mcp, "world_snapshot", Json::Null);
    let source_bytes = std::fs::read(&path).unwrap();
    let address = json!({"entity": scene_id, "component": PhysicsBody::ID.0, "field": "friction"});
    let plan = invoke(&mut mcp, "edit_plan_prefab_field_revert", address.clone());
    assert_eq!(plan["base_revision"], 8);
    assert_eq!(plan["commands"], 1);
    assert_eq!(plan["preview"][0]["before"], json!(Value::F64(0.75)));
    assert_eq!(
        plan["preview"][0]["after"],
        json!(Value::F64(f64::from(PhysicsBody::default().friction)))
    );
    assert_eq!(invoke(&mut mcp, "world_snapshot", Json::Null), draft);
    let receipt = invoke(&mut mcp, "edit_apply", json!({"plan_id": plan["plan_id"]}));
    assert_eq!(receipt["revision"], 9);
    let after = invoke(&mut mcp, "world_snapshot", Json::Null);
    let mut expected = draft.clone();
    expected["revision"] = json!(9);
    expected["data"]["revision"] = json!(9);
    expected["data"]["entities"][0]["revision"] = json!(9);
    let body = expected["data"]["entities"][0]["components"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|data| data["component"] == json!(PhysicsBody::ID.0))
        .unwrap();
    let friction = body["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field[0] == "friction")
        .unwrap();
    friction[1] = plan["preview"][0]["after"].clone();
    assert_eq!(after, expected);
    let noop = invoke(&mut mcp, "edit_plan_prefab_field_revert", address);
    assert_eq!(noop["commands"], 0);
    assert!(noop["plan_id"].is_null());
    assert_eq!(invoke(&mut mcp, "engine_history", Json::Null)["count"], 1);
    invoke(&mut mcp, "edit_undo", Json::Null);
    expected = draft;
    expected["revision"] = json!(10);
    expected["data"]["revision"] = json!(10);
    expected["data"]["entities"][0]["revision"] = json!(10);
    assert_eq!(invoke(&mut mcp, "world_snapshot", Json::Null), expected);
    assert_eq!(std::fs::read(path).unwrap(), source_bytes);
}

struct RemovePrefab(std::path::PathBuf);

impl Drop for RemovePrefab {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn initialize_negotiates_a_protocol_and_declares_tools() {
    let mut mcp = Mcp::new();
    let response = call(
        &mut mcp,
        "initialize",
        json!({"protocolVersion": "2025-06-18"}),
    );
    let result = &response["result"];
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert_eq!(result["serverInfo"]["name"], "xgc");
    assert!(result["capabilities"]["tools"].is_object());
}

#[test]
fn tools_list_exposes_every_agent_method() {
    let mut mcp = Mcp::new();
    let response = call(&mut mcp, "tools/list", Json::Null);
    let tools = response["result"]["tools"].as_array().unwrap();
    let description = invoke(&mut mcp, "engine_describe", json!({}));
    let methods = [
        "engine.describe",
        "engine.diagnostics",
        "engine.history",
        "engine.replay",
        "world.query",
        "world.get",
        "world.digest",
        "world.stats",
        "world.validate",
        "world.load",
        "world.save",
        "world.snapshot",
        "world.restore",
        "edit.plan",
        "edit.plan_prefab_instantiate",
        "edit.plan_prefab_field_revert",
        "edit.plan_prefab_revert",
        "edit.plan_prefab_apply",
        "edit.apply",
        "edit.revert",
        "edit.undo",
        "script.check",
        "world.explain",
        "sim.run",
        "sim.replay",
    ];
    assert_eq!(description["methods"], json!(methods));
    let details = description["method_details"].as_array().unwrap();
    assert_eq!(details.len(), methods.len());
    assert_eq!(tools.len(), methods.len());
    for ((tool, detail), method) in tools.iter().zip(details).zip(methods) {
        assert_eq!(detail["name"], method);
        assert_eq!(tool["name"], method.replace('.', "_"));
        assert_eq!(tool["description"], detail["description"]);
        assert_eq!(tool["inputSchema"], detail["input_schema"]);
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert!(!tool["description"].as_str().unwrap().is_empty());
        let response = call(&mut mcp, "tools/call", json!({"name": tool["name"]}));
        assert!(
            response["result"]["isError"].is_boolean(),
            "{method}: {response}"
        );
    }
}

#[test]
fn checks_inline_lua_through_the_same_tool() {
    let mut mcp = Mcp::new();
    let checked = invoke(
        &mut mcp,
        "script_check",
        json!({"source": "\nlocal = 5", "name": null}),
    );
    assert_eq!(checked["valid"], false);
    assert_eq!(checked["diagnostics"][0]["script"], "inline.lua");
    assert_eq!(checked["diagnostics"][0]["line"], 2);
    assert_eq!(
        checked["diagnostics"][0]["code"],
        xgc_base::diagnostics::SCRIPT_COMPILE
    );
}

#[test]
fn tools_advertise_their_actual_inputs() {
    let mut mcp = Mcp::new();
    let response = call(&mut mcp, "tools/list", Json::Null);
    let tools = response["result"]["tools"].as_array().unwrap();
    let schema =
        |name: &str| &tools.iter().find(|tool| tool["name"] == name).unwrap()["inputSchema"];

    let query = &schema("world_query")["properties"];
    assert_eq!(query["component"]["type"], json!(["string", "null"]));
    assert_eq!(query["offset"]["default"], 0);
    assert_eq!(query["cursor"]["type"], json!(["string", "null"]));
    assert_eq!(query["limit"]["default"], 100);
    assert_eq!(query["select"]["items"]["type"], "string");
    assert_eq!(
        query["format"]["enum"],
        json!(["rows", "columns", "compact", null])
    );
    assert_eq!(
        query["include_defaults"]["type"],
        json!(["boolean", "null"])
    );
    assert_eq!(query["include_defaults"]["default"], true);
    let filter = &query["filter"];
    assert_eq!(filter["required"], json!(["path", "op", "value"]));
    assert_eq!(
        filter["properties"]["op"]["enum"],
        json!(["eq", "ne", "lt", "le", "gt", "ge"])
    );
    assert_eq!(
        filter["properties"]["axis"]["enum"],
        json!(["x", "y", "z", "w", null])
    );

    for (name, field) in [
        ("world_get", "id"),
        ("world_load", "path"),
        ("world_save", "path"),
        ("world_restore", "data"),
        ("edit_plan", "commands"),
        ("edit_plan_prefab_revert", "entity"),
        ("edit_plan_prefab_apply", "entity"),
        ("edit_apply", "plan_id"),
        ("edit_revert", "tx_id"),
        ("script_check", "source"),
        ("world_explain", "id"),
    ] {
        assert_eq!(schema(name)["required"], json!([field]), "{name}");
        assert!(schema(name)["properties"][field].is_object(), "{name}");
    }
    let revert = schema("edit_plan_prefab_field_revert");
    assert_eq!(revert["required"], json!(["entity", "component", "field"]));
    assert_eq!(revert["properties"]["component"]["type"], "integer");
    assert_eq!(revert["properties"]["field"]["type"], "string");
    for (name, field) in [
        ("world_get", "id"),
        ("edit_plan_prefab_field_revert", "entity"),
        ("edit_plan_prefab_revert", "entity"),
        ("edit_plan_prefab_apply", "entity"),
        ("edit_apply", "plan_id"),
        ("edit_revert", "tx_id"),
    ] {
        let types = &schema(name)["properties"][field]["oneOf"];
        assert_eq!(types[0]["type"], "integer");
        assert_eq!(types[1]["type"], "string");
    }

    let apply = &schema("edit_apply")["properties"];
    assert_eq!(apply["idempotency_key"]["type"], json!(["string", "null"]));
    assert_eq!(apply["base_revision"]["oneOf"][0]["type"], "integer");
    assert_eq!(apply["base_revision"]["oneOf"][1]["type"], "string");
    assert_eq!(apply["base_revision"]["oneOf"][2]["type"], "null");

    assert_eq!(schema("sim_run")["properties"]["record"]["default"], false);
    assert_eq!(schema("sim_replay")["required"], json!(["trace_id"]));
    assert_eq!(schema("sim_replay")["additionalProperties"], false);

    let script = &schema("script_check")["properties"];
    assert_eq!(script["source"]["type"], "string");
    assert_eq!(script["name"]["type"], json!(["string", "null"]));
    assert_eq!(script["name"]["default"], "inline.lua");

    let explain = schema("world_explain");
    assert_eq!(
        explain["properties"]["camera"]["oneOf"][1]["type"],
        "string"
    );
    assert_eq!(explain["properties"]["eye"]["minItems"], 3);
    assert_eq!(explain["properties"]["eye"]["maxItems"], 3);
    assert_eq!(explain["properties"]["lod_bias"]["default"], 1.0);
    assert_eq!(explain["not"]["required"], json!(["camera", "eye"]));

    let variants = schema("edit_plan")["properties"]["commands"]["items"]["oneOf"]
        .as_array()
        .unwrap();
    let commands: Vec<_> = variants
        .iter()
        .map(|item| item["required"][0].as_str().unwrap())
        .collect();
    assert_eq!(
        commands,
        [
            "SetField",
            "AddComponent",
            "RemoveComponent",
            "Spawn",
            "Despawn",
            "Replace"
        ]
    );
    assert_eq!(
        variants[0]["properties"]["SetField"]["properties"]["entity"]["type"],
        "string"
    );
    // 视口变换与编辑器共用同一世界计划：`transform` 是 `edit.plan` 的可选输入，
    // 不新增工具（MCP 仍是 24 个），`commands` 仍是唯一必填项。
    let transform = &schema("edit_plan")["properties"]["transform"];
    assert_eq!(transform["type"], json!(["object", "null"]));
    assert_eq!(transform["additionalProperties"], false);
    assert_eq!(transform["required"], json!(["entity"]));
    for field in [
        "entity",
        "position",
        "local_position",
        "rotation",
        "euler_degrees",
        "rotate",
        "scale",
    ] {
        assert!(
            transform["properties"][field].is_object(),
            "edit_plan.transform.{field}"
        );
    }
    assert_eq!(transform["properties"]["position"]["minItems"], 3);
    assert_eq!(transform["properties"]["rotation"]["minItems"], 4);
    assert_eq!(transform["properties"]["euler_degrees"]["minItems"], 3);
    assert_eq!(
        transform["properties"]["rotate"]["required"],
        json!(["axis", "degrees"])
    );
    assert_eq!(
        transform["properties"]["rotate"]["additionalProperties"],
        false
    );
    assert_eq!(
        schema("world_restore")["properties"]["data"]["required"],
        json!(["revision", "next_id", "entities"])
    );
    assert_eq!(
        schema("world_restore")["$defs"]["EntityData"]["properties"]["id"]["type"],
        "string"
    );
    assert_eq!(
        schema("world_restore")["$defs"],
        schema("edit_plan")["$defs"]
    );
}

#[test]
fn tools_call_returns_text_content_from_the_agent() {
    let mut mcp = Mcp::new();
    let response = call(
        &mut mcp,
        "tools/call",
        json!({"name": "world_stats", "arguments": {}}),
    );
    let result = &response["result"];
    assert_eq!(result["isError"], false);
    let text = result["content"][0]["text"].as_str().unwrap();
    let value: Json = serde_json::from_str(text).unwrap();
    assert_eq!(value["entities"], 0);
}

#[test]
fn tools_forward_commands_snapshots_and_string_ids() {
    let mut mcp = Mcp::new();
    // 高于 JSON 客户端的安全整型范围，从编辑命令到世界快照都使用十进制字符串。
    let id = "9007199254740993";
    let plan = invoke(
        &mut mcp,
        "edit_plan",
        json!({
            "commands": [{"Spawn": {"data": {"id": id, "revision": 0, "components": []}}}]
        }),
    );
    assert_eq!(plan["valid"], true);
    let applied = invoke(
        &mut mcp,
        "edit_apply",
        json!({"plan_id": format!("+{}", plan["plan_id"])}),
    );
    let entity = invoke(&mut mcp, "world_get", json!({"id": id}));
    assert_eq!(entity["entity"]["id"], id);
    let explanation = invoke(&mut mcp, "world_explain", json!({"id": id, "eye": null}));
    assert_eq!(explanation["entity"], id);
    assert_eq!(explanation["render"]["reason"], "missing_model_component");
    let snapshot = invoke(&mut mcp, "world_snapshot", json!({}));
    let reverted = invoke(
        &mut mcp,
        "edit_revert",
        json!({"tx_id": applied["tx_id"].to_string()}),
    );
    assert_eq!(reverted["tx_id"], applied["tx_id"]);
    assert_eq!(
        invoke(&mut mcp, "world_get", json!({"id": id}))["entity"],
        Json::Null
    );
    let restored = invoke(&mut mcp, "world_restore", json!({"data": snapshot["data"]}));
    assert_eq!(restored["entities"], 1);
    assert_eq!(invoke(&mut mcp, "world_get", json!({"id": id})), entity);
}

#[test]
fn edit_apply_retries_the_success_and_wraps_key_conflicts() {
    let mut mcp = Mcp::new();
    let plan = invoke(&mut mcp, "edit_plan", json!({"commands": []}));
    let args = json!({"plan_id": plan["plan_id"], "base_revision": 0, "idempotency_key": "mcp"});
    let receipt = invoke(&mut mcp, "edit_apply", args.clone());
    assert_eq!(receipt, json!({"tx_id": 0, "revision": 0, "inverse": []}));
    assert_eq!(invoke(&mut mcp, "edit_apply", args), receipt);

    let other = invoke(&mut mcp, "edit_plan", json!({"commands": []}));
    let conflict = call(
        &mut mcp,
        "tools/call",
        json!({
            "name": "edit_apply", "arguments": {"plan_id": other["plan_id"], "idempotency_key": "mcp"}
        }),
    );
    assert!(conflict.get("error").is_none());
    assert_eq!(conflict["result"]["isError"], true);
    assert_eq!(conflict["result"]["content"][0]["type"], "text");
    assert!(conflict["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("idempotency_key"));
    assert_eq!(invoke(&mut mcp, "engine_history", json!({}))["count"], 1);
}

#[test]
fn unknown_tool_returns_invalid_params() {
    let mut mcp = Mcp::new();
    let response = call(
        &mut mcp,
        "tools/call",
        json!({"name": "nope", "arguments": {}}),
    );
    assert!(response.get("error").is_some());
    assert_eq!(response["error"]["code"], -32602);
}

#[test]
fn agent_failures_are_reported_as_is_error() {
    let mut mcp = Mcp::new();
    let response = call(
        &mut mcp,
        "tools/call",
        json!({"name": "edit_plan", "arguments": {}}),
    );
    let result = &response["result"];
    assert_eq!(result["isError"], true);
    assert!(result["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("缺少 commands"));
}

#[test]
fn edit_plan_transform_is_forwarded_by_mcp_to_the_shared_world_plan() {
    // MCP 只做协议适配：`transform` 原样转给 Agent，拒绝路径与 JSON-RPC 一致。
    let mut mcp = Mcp::new();
    let response = call(
        &mut mcp,
        "tools/call",
        json!({
            "name": "edit_plan",
            "arguments": {
                "commands": [],
                "transform": {"entity": "1", "position": [1.0, 0.0, 0.0]},
            },
        }),
    );
    let result = &response["result"];
    assert_eq!(result["isError"], true, "{response}");
    let text = result["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("实体 1 不存在"), "{text}");

    let mixed = call(
        &mut mcp,
        "tools/call",
        json!({
            "name": "edit_plan",
            "arguments": {
                "commands": [{"Spawn": {"data": {"id": "1", "revision": 0, "components": []}}}],
                "transform": {"entity": "1", "position": [1.0, 0.0, 0.0]},
            },
        }),
    );
    let mixed = &mixed["result"];
    assert_eq!(mixed["isError"], true, "{mixed}");
    assert!(
        mixed["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("不能同时提供"),
        "{mixed}"
    );
}

#[test]
fn notifications_and_bad_json() {
    let mut mcp = Mcp::new();
    let notification = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert!(mcp.handle_line(&notification.to_string()).is_none());
    assert!(mcp.handle_line("   ").is_none());
    let response: Json = serde_json::from_str(&mcp.handle_line("{").unwrap()).unwrap();
    assert_eq!(response["error"]["code"], -32700);
}
