//! 同一条编辑序列分别从 JSON-RPC 和 MCP 进入，失败时核对草稿和两个资产的原文。
use super::*;
use std::fs;
use xgc_agent::Mcp;
use xgc_world::{Command, Component, ComponentData, Parent, Transform, Value, Velocity};

#[test]
fn rpc_composition() {
    exercise(false);
}
#[test]
fn mcp_composition() {
    exercise(true);
}

fn exercise(mcp: bool) {
    let fixture = Project::new();
    let scene = fixture.path(FIRST);
    let base = fixture.path("Prefabs/base.prefab.json");
    let variant = fixture.path("Prefabs/variant.prefab.json");
    let guid = "0123456789abcdef0123456789abcdef";
    let reference = format!("guid://{guid}");
    let mut asset = EntityData::new(EntityId::from_raw(3));
    asset
        .components
        .push(ComponentData::from_component(&Transform::default()));
    save_prefab(
        &base,
        &PrefabDefinition::Flat {
            world: WorldData {
                next_id: 4,
                entities: vec![asset],
                ..Default::default()
            },
        },
    )
    .unwrap();
    fs::write(
        fixture.path("Prefabs/base.prefab.json.meta"),
        format!("(guid: {guid:?})"),
    )
    .unwrap();
    fs::write(
        fixture.path("Prefabs/variant.prefab.json.meta"),
        r#"(guid: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")"#,
    )
    .unwrap();
    fs::write(&variant,json!({"format_version": xgc_store::PREFAB_FORMAT_VERSION,"kind":"prefab",
        "payload":{"form":"variant","base":reference,"overrides":[],
        "structure":[{"op":"mount","nested":{"guid":reference,"parent":"3","members":[["3","4"]]}}]}}).to_string()).unwrap();
    let mut agent = Agent::new();
    let mut server = Mcp::new();
    let mut call = |method: &str, params: Json| -> Json {
        if !mcp {
            let r = response(&mut agent, method, params);
            if r["error"].is_object() {
                return json!({"failure":r["error"]});
            }
            return r["result"].clone();
        }
        let req = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":method.replace('.',"_"),"arguments":params}});
        let reply: Json =
            serde_json::from_str(&server.handle_line(&req.to_string()).unwrap()).unwrap();
        assert!(reply["result"]["isError"].is_boolean(), "{reply}");
        if reply["result"]["isError"] == true {
            return json!({"failure":reply});
        }
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    macro_rules! apply {
        ($method:expr,$params:expr) => {{
            let plan=call($method,$params);
            assert_eq!(plan["valid"],true,"{plan}");
            let receipt=call("edit.apply",json!({"plan_id":plan["plan_id"]}));
            assert!(receipt.get("failure").is_none(),"{receipt}");
            receipt
        }}
    }
    call("world.load", json!({"path":scene}));
    apply!(
        "edit.plan_prefab_instantiate",
        json!({"prefab":"Prefabs/variant.prefab.json"})
    );
    call("world.save", json!({"path":scene}));
    let root = EntityId::from_raw(10);
    let inner = EntityId::from_raw(11);
    let leaf = EntityId::from_raw(12);
    let mut data = EntityData::new(leaf);
    data.components
        .push(ComponentData::from_component(&Parent { entity: inner }));
    apply!(
        "edit.plan",
        json!({"commands":[Command::Spawn{data},Command::AddComponent{entity:inner,component:ComponentData::from_component(&Velocity::default())}]})
    );
    let selection = json!({"entity":root});
    let receipt = apply!("edit.plan_prefab_apply", selection.clone());
    assert_eq!(receipt["prefab"]["members"], 3);
    assert_eq!(fixture.next_id(), 14);
    call("world.save", json!({"path":scene}));
    apply!(
        "edit.plan",
        json!({"commands":[Command::Despawn{entity:leaf}]})
    );
    let receipt = apply!("edit.plan_prefab_apply", selection.clone());
    assert_eq!(receipt["prefab"]["members"], 2);
    let mut baseline = load_prefab_world(&base);
    baseline.entities[0].components[0]
        .fields
        .iter_mut()
        .find(|(k, _)| k == "position")
        .unwrap()
        .1 = Value::Vec3([8.0; 3]);
    save_prefab(&base, &PrefabDefinition::Flat { world: baseline }).unwrap();
    apply!("edit.plan_prefab_revert", json!({"entity":inner}));
    let snapshot = call("world.snapshot", json!({}));
    let world: WorldData = serde_json::from_value(snapshot["data"].clone()).unwrap();
    let row = world.entities.iter().find(|row| row.id == inner).unwrap();
    assert!(row.components.iter().any(|c| c.component == Velocity::ID));
    assert!(row.components.iter().any(|c| c
        .fields
        .contains(&("position".into(), Value::Vec3([8.0; 3])))));
    let plan = call("edit.plan_prefab_apply", selection);
    assert_eq!(plan["valid"], true, "{plan}");
    let original = fs::read(&variant).unwrap();
    let saved = fs::read(&scene).unwrap();
    let mut bytes = fs::read(&base).unwrap();
    bytes.push(b'\n');
    fs::write(&base, &bytes).unwrap();
    let error = call("edit.apply", json!({"plan_id":plan["plan_id"]}));
    assert!(error.get("failure").is_some(), "{error}");
    assert_eq!(fs::read(&variant).unwrap(), original);
    assert_eq!(fs::read(&scene).unwrap(), saved);
    assert_eq!(fs::read(&base).unwrap(), bytes);
    assert_eq!(call("world.snapshot", json!({})), snapshot);
}

fn load_prefab_world(path: &Path) -> WorldData {
    xgc_store::load_prefab(path).unwrap().into_flat().unwrap()
}
