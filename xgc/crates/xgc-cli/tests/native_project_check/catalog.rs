//! 公开目录中的缺省值经 CLI 和 MCP 构造后应产生同一个世界。

use std::process::Command;

use serde_json::{json, Value as Json};
use xgc_agent::Mcp;
use xgc_base::EntityId;
use xgc_reflect::ComponentId;
use xgc_store::save_world;
use xgc_world::{ComponentData, EntityData, WorldData};

use super::{xgc, Temp};

#[test]
fn published_catalog_constructs_the_same_world_in_cli_and_mcp() {
    let schema = stdout(xgc().arg("schema"));
    assert_eq!(schema, stdout(xgc().arg("schema")));
    let schema: Json = serde_json::from_slice(&schema).unwrap();
    let mut mcp = Mcp::new();
    assert_eq!(
        invoke(&mut mcp, "engine_describe", json!({}))["components"],
        schema
    );

    let types = schema["types"].as_array().unwrap();
    assert!(!types.is_empty());
    let mut data = WorldData {
        revision: 4,
        next_id: types.len() as u64,
        ..WorldData::default()
    };
    for (ordinal, component) in types.iter().enumerate() {
        let id = serde_json::from_value(component["id"].clone()).unwrap();
        let fields = component["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| {
                let name = field["name"].as_str().unwrap().to_owned();
                let default = serde_json::from_value(field["default"].clone()).unwrap();
                (name, default)
            })
            .collect();
        let mut entity = EntityData::new(EntityId::from_raw(ordinal as u64));
        entity.components.push(ComponentData {
            component: ComponentId(id),
            fields,
        });
        data.entities.push(entity);
    }

    let directory = Temp::new("catalog");
    let path = directory.0.join("world.json");
    save_world(&path, &data).unwrap();
    let imported = stdout(xgc().arg("import").arg(&path));
    let receipt = invoke(&mut mcp, "world_restore", json!({"data": &data}));
    assert_eq!(receipt["entities"], data.entities.len());
    assert_eq!(receipt["revision"], data.revision);
    let digest = invoke(&mut mcp, "world_digest", json!({}));
    assert_eq!(
        String::from_utf8(imported).unwrap().trim_end(),
        format!(
            "import: {} 个实体，revision {}，hash {}",
            data.entities.len(),
            data.revision,
            digest["state_hash"].as_str().unwrap()
        )
    );

    let snapshot = invoke(&mut mcp, "world_snapshot", json!({}))["data"].clone();
    for entity in &mut data.entities {
        entity.components[0].fields.clear();
    }
    // 缺省字段从工厂取值，也应得到与公开 schema 显式填写相同的完整快照。
    invoke(&mut mcp, "world_restore", json!({"data": &data}));
    assert_eq!(
        invoke(&mut mcp, "world_snapshot", json!({}))["data"],
        snapshot
    );
    invoke(&mut mcp, "world_restore", json!({"data": &snapshot}));
    assert_eq!(
        invoke(&mut mcp, "world_snapshot", json!({}))["data"],
        snapshot
    );
}

fn stdout(command: &mut Command) -> Vec<u8> {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

fn invoke(mcp: &mut Mcp, name: &str, arguments: Json) -> Json {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    });
    let response = mcp.handle_line(&request.to_string()).unwrap();
    let response: Json = serde_json::from_str(&response).unwrap();
    let result = &response["result"];
    assert_eq!(result["isError"], false, "{name}: {response}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}
