//! 视口变换的无头等价：`edit.plan` 的 `transform` 与编辑器 `transform_ops` 共用
//! `xgc_world::plan_transform`，父链 / 子节点 `GlobalTransform` 在计划预览里逐字段可见，
//! 提交走同一份 `World::plan` / `World::apply` 与项目事务；旧 `edit.plan` 只认 `commands`，
//! 带 `transform` 的请求不会产生任何变换命令，所以这些用例在旧实现下先红。

use serde_json::{json, Value as Json};
use xgc_agent::Agent;
use xgc_base::EntityId;
use xgc_reflect::Component;
use xgc_store::{load_project, load_world, save_world};
use xgc_world::{
    plan_transform, ComponentData, EntityData, GlobalTransform, Name, Parent, Transform,
    TransformIntent, Value as FieldValue, World, WorldData,
};

use super::{load, response, result, save, Project, FIRST, SECOND};

const Y90: [f32; 4] = [0.0, 0.707_106_77, 0.0, 0.707_106_77];
const TRANSFORM: u32 = Transform::ID.0;
const GLOBAL: u32 = GlobalTransform::ID.0;

fn pose(position: [f32; 3], rotation: [f32; 4], scale: [f32; 3]) -> Transform {
    Transform {
        position,
        rotation,
        scale,
    }
}

fn entity(data: &WorldData, id: EntityId) -> &EntityData {
    data.entities
        .iter()
        .find(|entity| entity.id == id)
        .unwrap_or_else(|| panic!("快照里缺少实体 {id}"))
}

/// 基准场景：1 号平台（根，`(10,0,0)` 绕 Y 90°）→ 2 号子局部 `(1,0,0)` → 3 号孙局部 `(0,2,0)`。
/// 子 / 孙的 `GlobalTransform` 故意停在过期值 `[0,0,0]`，钉住「按父链重算」。
fn chain_scene() -> WorldData {
    let mut entities = Vec::new();
    let mut parent = EntityData::new(EntityId::from_raw(1));
    parent.components = vec![
        ComponentData::from_component(&Name {
            value: "platform".into(),
        }),
        ComponentData::from_component(&pose([10.0, 0.0, 0.0], Y90, [1.0; 3])),
        ComponentData::from_component(&GlobalTransform {
            position: [10.0, 0.0, 0.0],
            rotation: Y90,
            scale: [1.0; 3],
        }),
    ];
    entities.push(parent);
    let mut child = EntityData::new(EntityId::from_raw(2));
    child.components = vec![
        ComponentData::from_component(&Name {
            value: "child".into(),
        }),
        ComponentData::from_component(&pose([1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [1.0; 3])),
        ComponentData::from_component(&Parent {
            entity: EntityId::from_raw(1),
        }),
        ComponentData::from_component(&GlobalTransform::default()),
    ];
    entities.push(child);
    let mut grandchild = EntityData::new(EntityId::from_raw(3));
    grandchild.components = vec![
        ComponentData::from_component(&Name {
            value: "grandchild".into(),
        }),
        ComponentData::from_component(&pose([0.0, 2.0, 0.0], [0.0, 0.0, 0.0, 1.0], [1.0; 3])),
        ComponentData::from_component(&Parent {
            entity: EntityId::from_raw(2),
        }),
        ComponentData::from_component(&GlobalTransform::default()),
    ];
    entities.push(grandchild);
    let mut bare = EntityData::new(EntityId::from_raw(4));
    bare.components = vec![ComponentData::from_component(&Name {
        value: "no-transform".into(),
    })];
    entities.push(bare);
    WorldData {
        revision: 3,
        next_id: 10,
        environment: Default::default(),
        entities,
    }
}

fn fixture_with_chain() -> Project {
    let fixture = Project::new();
    save_world(&fixture.path(FIRST), &chain_scene()).unwrap();
    fixture
}

fn editor_intent() -> Json {
    // 与编辑器视口 / `transform_parity_native_project` 的编辑器入口同一组变换意图。
    json!({
        "entity": "1",
        "position": [2.5, 1.5, -4.0],
        "rotate": {"axis": [0.0, 1.0, 0.0], "degrees": 90.0},
        "scale": [1.5, 2.0, 0.75],
    })
}

fn set_field<'a>(preview: &'a Json, entity: &str, component: u32, field: &str) -> &'a Json {
    preview
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            item["kind"] == "set_field"
                && item["entity"] == entity
                && item["component"] == component
                && item["field"] == field
        })
        .unwrap_or_else(|| panic!("预览缺少 {entity}/{component}/{field}：{preview}"))
}

fn assert_vec3(actual: &Json, expected: [f32; 3]) {
    // 预览里的 `before` 是带 kind 标签的字段值 `{kind, value}`；兼容裸数组便于复用。
    let raw = actual.get("value").unwrap_or(actual);
    let values: Vec<f64> = raw
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_f64().unwrap())
        .collect();
    assert_eq!(values.len(), 3, "{actual}");
    for (actual, expected) in values.iter().zip(expected) {
        assert!(
            (actual - f64::from(expected)).abs() < 1e-4,
            "期望 {expected:?}，实际 {values:?}"
        );
    }
}

#[test]
fn edit_plan_transform_previews_and_matches_shared_world_plan() {
    let fixture = fixture_with_chain();
    let second_before = std::fs::read(fixture.path(SECOND)).unwrap();
    let mut agent = Agent::new();
    let loaded = load(&mut agent, &fixture.path(FIRST));
    assert_eq!(loaded["revision"], 3);
    assert_eq!(loaded["next_entity_id"], "10");
    let before = result(&mut agent, "world.snapshot", Json::Null);
    let before_data: WorldData = serde_json::from_value(before["data"].clone()).unwrap();

    let plan = result(
        &mut agent,
        "edit.plan",
        json!({"commands": [], "transform": editor_intent()}),
    );
    assert_eq!(plan["valid"], true, "{plan}");
    assert_eq!(plan["base_revision"], 3);
    // 根节点局部 `Transform` 的 position / rotation（Y90° 增量叠在旧 Y180° 之前 → Y180° 的
    // 反向？不，旧值本就是 Y90°，增量为 +90° → 局部 180°）/ scale 改变；子 / 孙局部不动，
    // 它们的 `GlobalTransform` 从过期值 [0,0,0] 由父链重算：子局部 (1,0,0) 在根
    // (2.5,1.5,-4) 绕 Y180° 缩放 (1.5,2,0.75) 后 → (2.5,1.5,-5.5)；孙 → (2.5,5.5,-5.5)。
    // 每条改变字段一条 set_field：根局部 3 + 根全局 3 + 子全局 3 + 孙全局 3 = 12。
    assert_eq!(plan["commands"], 12, "{plan}");
    assert_vec3(
        &set_field(&plan["preview"], "1", TRANSFORM, "position")["before"],
        [10.0, 0.0, 0.0],
    );
    assert_vec3(
        &set_field(&plan["preview"], "2", GLOBAL, "position")["before"],
        [0.0, 0.0, 0.0],
    );
    assert_vec3(
        &set_field(&plan["preview"], "3", GLOBAL, "position")["before"],
        [0.0, 0.0, 0.0],
    );
    assert!(
        plan["preview"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] == "set_field"),
        "{plan}"
    );
    // 预览必须只读：快照、历史、水位与磁盘都不动。
    assert_eq!(result(&mut agent, "world.snapshot", Json::Null), before);
    assert_eq!(result(&mut agent, "engine.history", Json::Null)["count"], 0);
    assert_eq!(fixture.next_id(), 10);
    assert_eq!(load_world(&fixture.path(FIRST)).unwrap(), chain_scene());

    // 同一意图直接走共享计划 + `World::plan` / `apply`，终态必须逐字段一致。
    let mut direct = World::new();
    direct.restore_world_data(&chain_scene()).unwrap();
    let intent = TransformIntent::new(EntityId::from_raw(1))
        .position([2.5, 1.5, -4.0])
        .rotate([0.0, 1.0, 0.0], 90.0)
        .scale([1.5, 2.0, 0.75]);
    let commands = plan_transform(&direct, &intent).unwrap();
    assert_eq!(commands.len(), 12);
    let direct_plan = direct.plan(commands);
    assert!(direct_plan.is_valid(), "{:?}", direct_plan.diagnostics);
    direct.apply(&direct_plan).unwrap();

    let receipt = result(
        &mut agent,
        "edit.apply",
        json!({"plan_id": plan["plan_id"], "base_revision": 3}),
    );
    assert_eq!(receipt["revision"], 4, "{receipt}");
    assert_eq!(
        receipt["inverse"].as_array().unwrap().len(),
        12,
        "{receipt}"
    );
    let snapshot = result(&mut agent, "world.snapshot", Json::Null);
    let data: WorldData = serde_json::from_value(snapshot["data"].clone()).unwrap();
    assert_eq!(
        data,
        direct.world_data(),
        "无头 edit.plan 与共享计划终态必须逐字段一致"
    );
    assert_eq!(
        result(&mut agent, "world.validate", Json::Null)["valid"],
        true
    );
    assert_eq!(result(&mut agent, "engine.history", Json::Null)["count"], 1);

    let saved = save(&mut agent, &fixture.path(FIRST));
    assert_eq!(saved["revision"], 4);
    assert_eq!(
        load_world(&fixture.path(FIRST)).unwrap(),
        direct.world_data()
    );
    assert_eq!(std::fs::read(fixture.path(SECOND)).unwrap(), second_before);
    assert_eq!(fixture.next_id(), 10, "纯变换不领新实体 ID，项目水位不动");
    assert_eq!(
        load_project(&fixture.path("project.xgc"))
            .unwrap()
            .next_entity_id,
        10
    );

    // 事务一致：撤销回到变换前的过期世界，重做回到共享计划的终态。
    // 撤销 / 重做是各自的一笔新事务，世界与实体的 `revision` 会前进（5 / 6），
    // 所以内容比对剥离 `revision`，单独钉住版本号。
    let content = |data: &WorldData| -> Vec<(EntityId, Vec<ComponentData>)> {
        data.entities
            .iter()
            .map(|entity| (entity.id, entity.components.clone()))
            .collect()
    };
    let undo_receipt = result(&mut agent, "edit.undo", Json::Null);
    assert_eq!(undo_receipt["revision"], 5, "{undo_receipt}");
    let undone: WorldData =
        serde_json::from_value(result(&mut agent, "world.snapshot", Json::Null)["data"].clone())
            .unwrap();
    assert_eq!(undone.revision, 5);
    assert_eq!(
        content(&undone),
        content(&before_data),
        "撤销后内容应回到变换前"
    );
    assert_eq!(undone.next_id, before_data.next_id);

    // 撤销之后重新规划同一意图（替代尚无的 redo 协议入口）：从 revision 5 重放应回到同一终态。
    let replay = result(
        &mut agent,
        "edit.plan",
        json!({"commands": [], "transform": editor_intent()}),
    );
    assert_eq!(replay["valid"], true, "{replay}");
    assert_eq!(replay["base_revision"], 5, "{replay}");
    let replay_receipt = result(
        &mut agent,
        "edit.apply",
        json!({"plan_id": replay["plan_id"], "base_revision": 5}),
    );
    assert_eq!(replay_receipt["revision"], 6, "{replay_receipt}");
    let redone: WorldData =
        serde_json::from_value(result(&mut agent, "world.snapshot", Json::Null)["data"].clone())
            .unwrap();
    assert_eq!(redone.revision, 6);
    assert_eq!(
        content(&redone),
        content(&data),
        "撤销后重放同一意图应回到共享计划终态"
    );
    assert_eq!(redone.next_id, data.next_id);
}

#[test]
fn edit_plan_transform_euler_and_local_position_share_yxz_and_world_helpers() {
    let fixture = fixture_with_chain();
    let mut agent = Agent::new();
    load(&mut agent, &fixture.path(FIRST));

    // 根节点：`euler_degrees` 走 `xgc_script::euler_to_quat`（YXZ），与显式 `rotation`
    // 及编辑器 Inspector 的四元数语义同一套换算；`local_position` 直接写局部位置。
    let euler = [15.0_f32, 30.0, 0.0];
    let plan = result(
        &mut agent,
        "edit.plan",
        json!({
            "commands": [],
            "transform": {"entity": 1, "euler_degrees": euler, "local_position": [1.0, 2.0, 3.0]},
        }),
    );
    assert_eq!(plan["valid"], true, "{plan}");
    // 根局部 position + rotation（2）；根全局 position + rotation（2）；子 / 孙全局各
    // position + rotation（2+2）；scale 未变不写：共 8 条。
    assert_eq!(plan["commands"], 8, "{plan}");
    result(
        &mut agent,
        "edit.apply",
        json!({"plan_id": plan["plan_id"], "base_revision": 3}),
    );
    let snapshot = result(&mut agent, "world.snapshot", Json::Null);
    let data: WorldData = serde_json::from_value(snapshot["data"].clone()).unwrap();
    let root = entity(&data, EntityId::from_raw(1));
    let local = root
        .components
        .iter()
        .find(|component| component.component == Transform::ID)
        .unwrap();
    let expected = xgc_script::euler_to_quat(euler);
    let roundtrip = xgc_script::quat_to_euler(expected);
    for (actual, want) in roundtrip.iter().zip(euler) {
        assert!(
            (actual - want).abs() < 1e-3,
            "YXZ 往返：{roundtrip:?} vs {euler:?}"
        );
    }
    let rotation = local
        .fields
        .iter()
        .find(|(name, _)| name == "rotation")
        .unwrap()
        .1
        .clone();
    let FieldValue::Quat(values) = rotation else {
        panic!("rotation 不是四元数：{rotation:?}");
    };
    for (actual, want) in values.iter().zip(expected) {
        assert!(
            (actual - f64::from(want)).abs() < 1e-5,
            "euler_degrees 必须走 euler_to_quat(YXZ)：{values:?} vs {expected:?}"
        );
    }
    assert_eq!(
        root.components
            .iter()
            .find(|c| c.component == Transform::ID)
            .unwrap()
            .fields
            .iter()
            .find(|(name, _)| name == "position")
            .unwrap()
            .1,
        FieldValue::Vec3([1.0, 2.0, 3.0])
    );
    let global = root
        .components
        .iter()
        .find(|component| component.component == GlobalTransform::ID)
        .unwrap();
    assert_eq!(
        global
            .fields
            .iter()
            .find(|(name, _)| name == "position")
            .unwrap()
            .1,
        FieldValue::Vec3([1.0, 2.0, 3.0]),
        "根节点全局位置 = 局部位置"
    );

    // 子节点用 `rotation` 显式四元数（局部空间）时，全局朝向 = 父全局朝向 * 局部朝向。
    let child_plan = result(
        &mut agent,
        "edit.plan",
        json!({"commands": [], "transform": {"entity": "2", "rotation": Y90, "scale": [2.0, 2.0, 2.0]}}),
    );
    assert_eq!(child_plan["valid"], true, "{child_plan}");
    result(
        &mut agent,
        "edit.apply",
        json!({"plan_id": child_plan["plan_id"]}),
    );
    let snapshot = result(&mut agent, "world.snapshot", Json::Null);
    let data: WorldData = serde_json::from_value(snapshot["data"].clone()).unwrap();
    let child = entity(&data, EntityId::from_raw(2));
    let child_local = child
        .components
        .iter()
        .find(|component| component.component == Transform::ID)
        .unwrap();
    assert_eq!(
        child_local
            .fields
            .iter()
            .find(|(name, _)| name == "rotation")
            .unwrap()
            .1,
        FieldValue::Quat(Y90.map(f64::from)),
        "Inspector / edit.plan 的局部四元数原样落盘"
    );
    let child_global = child
        .components
        .iter()
        .find(|component| component.component == GlobalTransform::ID)
        .unwrap();
    let child_rotation = child_global
        .fields
        .iter()
        .find(|(name, _)| name == "rotation")
        .unwrap()
        .1
        .clone();
    // 父节点初始朝向东 Y90，再叠 `euler_degrees = [15,30,0]`（YXZ）→ 局部朝向是 euler 结果，
    // 子节点局部朝向 Y90、缩放 2 后的全局朝向 = compose(父全局, 子局部) 的朝向。
    let parent_global = GlobalTransform {
        position: [1.0, 2.0, 3.0],
        rotation: expected,
        scale: [1.0; 3],
    };
    let child_local = Transform {
        position: [1.0, 0.0, 0.0],
        rotation: Y90,
        scale: [2.0; 3],
    };
    let want = GlobalTransform::compose(&parent_global, &child_local);
    assert_eq!(
        child_rotation,
        FieldValue::Quat(want.rotation.map(f64::from)),
        "子全局朝向 = compose(父全局, 子局部)",
    );
}

#[test]
fn edit_plan_transform_rejects_bad_input_without_side_effects() {
    let fixture = fixture_with_chain();
    let mut agent = Agent::new();
    load(&mut agent, &fixture.path(FIRST));
    let before = result(&mut agent, "world.snapshot", Json::Null);
    let file_before = std::fs::read(fixture.path(FIRST)).unwrap();

    let cases: Vec<(Json, &str)> = vec![
        (
            json!({"commands": [{"Spawn": {"data": {"id": "9", "revision": 0, "components": []}}}],
                   "transform": {"entity": "1", "position": [1.0, 0.0, 0.0]}}),
            "不能同时提供",
        ),
        (
            json!({"commands": [], "transform": {"entity": "999", "position": [1.0, 0.0, 0.0]}}),
            "不存在",
        ),
        (
            json!({"commands": [], "transform": {"entity": "4", "position": [1.0, 0.0, 0.0]}}),
            "没有 Transform",
        ),
        (
            json!({"commands": [], "transform": {"entity": "1", "position": [1.0, 0.0, 0.0], "local_position": [1.0, 0.0, 0.0]}}),
            "position 与 local_position 不能同时提供",
        ),
        (
            json!({"commands": [], "transform": {"entity": "1", "rotation": Y90, "euler_degrees": [0.0, 90.0, 0.0]}}),
            "只能提供一个",
        ),
        (
            json!({"commands": [], "transform": {"entity": "1", "rotate": {"axis": [0.0, 1.0, 0.0]}}}),
            "缺少 degrees",
        ),
        (
            json!({"commands": [], "transform": {"entity": "1"}}),
            "至少需要",
        ),
        (
            json!({"commands": [], "transform": {"entity": "1", "position": [1.0, 0.0, 0.0], "yaw": 30.0}}),
            "未知字段",
        ),
        (
            json!({"commands": [], "transform": {"entity": "1", "position": [1e40, 0.0, 0.0]}}),
            "有限",
        ),
        (
            json!({"commands": [], "transform": {"entity": "1", "scale": [1.0, 2.0]}}),
            "三个坐标",
        ),
    ];
    for (params, needle) in cases {
        let reply = response(&mut agent, "edit.plan", params.clone());
        assert_eq!(reply["error"]["code"], -32000, "{params}: {reply}");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(
            message.contains(needle),
            "{params}: 期望含「{needle}」，实际：{message}"
        );
    }

    // 所有拒绝路径都不得改世界、历史、水位或磁盘。
    assert_eq!(result(&mut agent, "world.snapshot", Json::Null), before);
    assert_eq!(result(&mut agent, "engine.history", Json::Null)["count"], 0);
    assert_eq!(fixture.next_id(), 10);
    assert_eq!(std::fs::read(fixture.path(FIRST)).unwrap(), file_before);
}
