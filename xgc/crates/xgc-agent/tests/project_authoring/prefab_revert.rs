//! 无头整树 Revert：只读预览、按来源保留 ID、只给新增成员领号，提交走项目事务。

use serde_json::{json, Value as Json};
use xgc_agent::Agent;
use xgc_store::{load_project, save_prefab, PrefabDefinition};
use xgc_world::{
    Component, GlobalTransform, Name, Parent, PrefabInstance, Transform, World, WorldData,
};

use super::{load, response, result, Project, FIRST};

pub(super) const PATH: &str = "Prefabs/pillar.prefab.json";
pub(super) const GUID: &str = "guid://0123456789abcdef0123456789abcdef";
const PARENT: u32 = Parent::ID.0;
const GLOBAL: u32 = GlobalTransform::ID.0;

fn pose(position: [f32; 3]) -> Transform {
    Transform {
        position,
        ..Transform::default()
    }
}

pub(super) fn write_asset(fixture: &Project, child_position: [f32; 3], leaf: Option<[f32; 3]>) {
    let mut asset = World::new();
    let root = asset.spawn((
        Name {
            value: "pillar".into(),
        },
        Transform::default(),
        GlobalTransform::default(),
    ));
    let root = asset.entity(root).unwrap();
    let child_pose = pose(child_position);
    asset.spawn((
        Name {
            value: "child".into(),
        },
        Parent { entity: root },
        child_pose,
        GlobalTransform::from_local(&child_pose),
    ));
    if let Some(position) = leaf {
        let leaf_pose = pose(position);
        asset.spawn((
            Name {
                value: "leaf".into(),
            },
            Parent { entity: root },
            leaf_pose,
            GlobalTransform::from_local(&leaf_pose),
        ));
    }
    save_prefab(
        &fixture.path(PATH),
        &PrefabDefinition::Flat {
            world: asset.world_data(),
        },
    )
    .unwrap();
    std::fs::write(
        fixture.path(&format!("{PATH}.meta")),
        format!("(guid: {:?})", GUID.strip_prefix("guid://").unwrap()),
    )
    .unwrap();
}

pub(super) fn place(agent: &mut Agent, fixture: &Project) {
    load(agent, &fixture.path(FIRST));
    let plan = result(
        agent,
        "edit.plan_prefab_instantiate",
        json!({"prefab": PATH, "position": [7, 2, -4]}),
    );
    assert_eq!(plan["root"], "10", "{plan}");
    result(
        agent,
        "edit.apply",
        json!({"plan_id": plan["plan_id"], "idempotency_key": "place-pillar"}),
    );
    assert_eq!(fixture.next_id(), 12);
}

fn components(entity: &Json) -> Vec<(u32, Json)> {
    entity["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|component| {
            (
                component["component"].as_u64().unwrap() as u32,
                component.clone(),
            )
        })
        .collect()
}

fn field(value: &Json, name: &str) -> Json {
    // 快照里的字段值是 `{kind, value}` 包装；预览的 after 直接是值，两种都兼容。
    let raw = value["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field[0] == name)
        .unwrap_or_else(|| panic!("缺少字段 {name}：{value}"))[1]
        .clone();
    raw.get("value").cloned().unwrap_or(raw)
}

#[test]
fn prefab_revert_plan_is_read_only_and_keeps_instance_ids() {
    let fixture = Project::new();
    write_asset(&fixture, [1.0, 2.0, 3.0], None);
    let mut agent = Agent::new();
    place(&mut agent, &fixture);
    let path = fixture.path(FIRST);
    let scene_bytes = std::fs::read(&path).unwrap();

    // 资产变化：已有子成员换局部变换，并新增一个叶成员；新成员必须领新 ID。
    write_asset(&fixture, [4.0, 5.0, 6.0], Some([0.0, 3.0, 0.0]));

    let baseline = result(&mut agent, "world.snapshot", Json::Null);
    let plan = result(&mut agent, "edit.plan_prefab_revert", json!({"entity": 11}));
    assert_eq!(plan["valid"], true, "{plan}");
    assert_eq!(plan["base_revision"], 4);
    assert_eq!(plan["root"], "10");
    assert_eq!(
        plan["entities"],
        json!([
            {"source_id": "0", "entity": "10"},
            {"source_id": "1", "entity": "11"},
            {"source_id": "2", "entity": "12"},
        ])
    );
    assert_eq!(plan["commands"], 3, "{plan}");
    let preview = plan["preview"].as_array().unwrap();
    let replaced: Vec<_> = preview
        .iter()
        .filter(|item| item["kind"] == "replace")
        .map(|item| item["entity"].as_str().unwrap())
        .collect();
    assert_eq!(replaced, ["10", "11"], "{preview:?}");
    let spawned: Vec<_> = preview
        .iter()
        .filter(|item| item["kind"] == "spawn")
        .map(|item| item["entity"].as_str().unwrap())
        .collect();
    assert_eq!(spawned, ["12"], "{preview:?}");
    // 预览只承诺命令种类与目标实体；根的放置位置与外部父节点在提交后的快照里核对。
    let root_preview = preview
        .iter()
        .find(|item| item["kind"] == "replace" && item["entity"] == "10")
        .unwrap();
    let root_components = root_preview["components"].as_array().unwrap();
    assert!(
        root_components.contains(&json!(Transform::ID.0)),
        "{root_preview}"
    );
    assert!(
        root_components.contains(&json!(PrefabInstance::ID.0)),
        "{root_preview}"
    );

    // 预览必须完全只读：世界、历史、项目水位、磁盘场景都不动。
    assert_eq!(result(&mut agent, "world.snapshot", Json::Null), baseline);
    assert_eq!(result(&mut agent, "engine.history", Json::Null)["count"], 1);
    assert_eq!(fixture.next_id(), 12);
    assert_eq!(std::fs::read(&path).unwrap(), scene_bytes);

    let apply = json!({"plan_id": plan["plan_id"], "idempotency_key": "revert-pillar"});
    let receipt = result(&mut agent, "edit.apply", apply.clone());
    assert_eq!(receipt["revision"], 5);
    assert_eq!(receipt["inverse"].as_array().unwrap().len(), 3);
    // 幂等重试不重复领号；项目 ID 水位在提交时推进一次。
    assert_eq!(result(&mut agent, "edit.apply", apply), receipt);
    assert_eq!(fixture.next_id(), 13);
    assert_eq!(
        load_project(&fixture.path("project.xgc"))
            .unwrap()
            .next_entity_id,
        13
    );
    assert_eq!(result(&mut agent, "engine.history", Json::Null)["count"], 2);
    assert_eq!(std::fs::read(&path).unwrap(), scene_bytes);

    let after = result(&mut agent, "world.snapshot", Json::Null);
    let entities = after["data"]["entities"].as_array().unwrap();
    let find = |id: u64| {
        entities
            .iter()
            .find(|entity| entity["id"] == json!(id.to_string()))
            .unwrap_or_else(|| panic!("缺少实体 {id}"))
    };
    // 已有成员保持原 ID；根实体保留摆放位置与根身份。
    let root = components(find(10));
    let root_transform = &root
        .iter()
        .find(|(id, _)| *id == Transform::ID.0)
        .unwrap()
        .1;
    assert_eq!(field(root_transform, "position"), json!([7.0, 2.0, -4.0]));
    let root_instance = &root
        .iter()
        .find(|(id, _)| *id == PrefabInstance::ID.0)
        .unwrap()
        .1;
    assert_eq!(field(root_instance, "root"), json!(true));
    assert_eq!(field(root_instance, "source"), json!(GUID));
    assert!(
        !root.iter().any(|(id, _)| *id == PARENT),
        "根不应被塞进资产父节点"
    );
    // 子成员恢复资产局部变换，世界变换按根摆放重算。
    let child = components(find(11));
    let child_transform = &child
        .iter()
        .find(|(id, _)| *id == Transform::ID.0)
        .unwrap()
        .1;
    assert_eq!(field(child_transform, "position"), json!([4.0, 5.0, 6.0]));
    let child_global = &child.iter().find(|(id, _)| *id == GLOBAL).unwrap().1;
    assert_eq!(field(child_global, "position"), json!([11.0, 7.0, 2.0]));
    // 新增成员领到新 ID（12），来源 ID 是资产里的叶成员（2），不是复用的旧成员。
    let leaf = components(find(12));
    let leaf_instance = &leaf
        .iter()
        .find(|(id, _)| *id == PrefabInstance::ID.0)
        .unwrap()
        .1;
    assert_eq!(field(leaf_instance, "source_id"), json!(2));
    assert_eq!(field(leaf_instance, "root"), json!(false));
    let leaf_parent = &leaf.iter().find(|(id, _)| *id == PARENT).unwrap().1;
    assert_eq!(field(leaf_parent, "entity"), json!(10));
    let leaf_transform = &leaf
        .iter()
        .find(|(id, _)| *id == Transform::ID.0)
        .unwrap()
        .1;
    assert_eq!(field(leaf_transform, "position"), json!([0.0, 3.0, 0.0]));
    assert_eq!(find(12)["components"].as_array().unwrap().len(), 5);
    // 原有成员与新增成员之外没有别的变化。
    let untouched = baseline["data"]["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entity| entity["id"] != json!("10") && entity["id"] != json!("11"))
        .expect("基线应有非实例实体");
    assert_eq!(
        entities
            .iter()
            .find(|entity| entity["id"] == untouched["id"])
            .unwrap(),
        untouched
    );

    // 撤销只还原编辑草稿；已保留的项目水位与磁盘不回滚（与实例化落盘语义一致）。
    let undo = result(&mut agent, "edit.undo", Json::Null);
    assert_eq!(undo["revision"], 6);
    let undone = result(&mut agent, "world.snapshot", Json::Null);
    // Undo 后实体 revision 会被推进到当前世界版本；只比对身份与组件内容。
    let strip = |entities: &Json| -> Vec<Json> {
        entities
            .as_array()
            .unwrap()
            .iter()
            .map(|entity| json!({"id": entity["id"], "components": entity["components"]}))
            .collect()
    };
    assert_eq!(
        strip(&undone["data"]["entities"]),
        strip(&baseline["data"]["entities"])
    );
    assert_eq!(fixture.next_id(), 13);
}

#[test]
fn prefab_revert_reports_missing_instance_and_empty_asset_without_side_effects() {
    let fixture = Project::new();
    write_asset(&fixture, [1.0, 2.0, 3.0], None);
    let mut agent = Agent::new();
    place(&mut agent, &fixture);
    let before = result(&mut agent, "world.snapshot", Json::Null);

    for entity in [1, 99] {
        let rejected = response(
            &mut agent,
            "edit.plan_prefab_revert",
            json!({"entity": entity}),
        );
        assert_eq!(rejected["error"]["code"], -32000, "{rejected}");
        assert!(
            rejected["error"]["message"]
                .as_str()
                .unwrap()
                .contains("没有预制体来源"),
            "{rejected}"
        );
    }

    // 实例来源指向一个空资产：拒绝且不落任何实体 / ID / 历史变化。
    save_prefab(
        &fixture.path(PATH),
        &PrefabDefinition::Flat {
            world: WorldData::default(),
        },
    )
    .unwrap();
    let rejected = response(&mut agent, "edit.plan_prefab_revert", json!({"entity": 11}));
    assert_eq!(rejected["error"]["code"], -32000, "{rejected}");
    assert!(
        rejected["error"]["message"]
            .as_str()
            .unwrap()
            .contains("预制体"),
        "{rejected}"
    );
    assert_eq!(result(&mut agent, "world.snapshot", Json::Null), before);
    assert_eq!(result(&mut agent, "engine.history", Json::Null)["count"], 1);
    assert_eq!(fixture.next_id(), 12);

    // 结构合法但调用方实体 ID 非数字时走参数校验，不吞成“没有来源”。
    let invalid = response(
        &mut agent,
        "edit.plan_prefab_revert",
        json!({"entity": "not-an-id"}),
    );
    assert_eq!(invalid["error"]["code"], -32000, "{invalid}");
    assert!(
        invalid["error"]["message"]
            .as_str()
            .unwrap()
            .contains("不是十进制 u64"),
        "{invalid}"
    );
}
