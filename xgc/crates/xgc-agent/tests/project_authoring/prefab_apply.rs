//! 共享资产与场景草稿的提交边界，使用与整树 Revert 相同的项目和实例。

use std::fs;

use serde_json::{json, Value as Json};
use xgc_agent::Agent;
use xgc_base::EntityId;
use xgc_store::{load_prefab, load_world};
use xgc_world::{
    Command, Component, ComponentData, EntityData, Name, Parent, PrefabInstance, Transform,
    Velocity,
};

use super::prefab_revert::{place, write_asset, GUID, PATH};
use super::{response, result, save, Project, FIRST};

fn prepared() -> (Project, Agent<'static>) {
    let fixture = Project::new();
    write_asset(&fixture, [1.0, 2.0, 3.0], None);
    let mut agent = Agent::new();
    place(&mut agent, &fixture);
    save(&mut agent, &fixture.path(FIRST));
    (fixture, agent)
}

fn edit(agent: &mut Agent, command: Command) {
    let plan = result(agent, "edit.plan", json!({"commands": [command]}));
    assert_eq!(plan["valid"], true, "{plan}");
    result(agent, "edit.apply", json!({"plan_id": plan["plan_id"]}));
}

fn add_velocity(agent: &mut Agent) {
    edit(
        agent,
        Command::AddComponent {
            entity: EntityId::from_raw(11),
            component: ComponentData::from_component(&Velocity::default()),
        },
    );
}

#[test]
fn standalone_prefab_apply_uses_the_loaded_file_and_preserves_document_guards() {
    let (fixture, _) = prepared();
    let scene = fixture.path("standalone.json");
    let asset = fixture.path(PATH).canonicalize().unwrap();
    let mut world = xgc_world::World::new();
    world
        .restore_world_data(&load_world(&fixture.path(FIRST)).unwrap())
        .unwrap();
    for id in [10, 11] {
        let key = world.key(EntityId::from_raw(id)).unwrap();
        world.get_mut::<PrefabInstance>(key).unwrap().source = asset.to_str().unwrap().into();
    }
    xgc_store::save_world(&scene, &world.world_data()).unwrap();
    let mut agent = Agent::new();
    super::load(&mut agent, &scene);
    add_velocity(&mut agent);
    let before = fs::read(&scene).unwrap();
    let plan = preview(&mut agent);
    let receipt = result(&mut agent, "edit.apply", json!({"plan_id":plan["plan_id"]}));
    assert_eq!(receipt["prefab"]["members"], 2);
    assert_eq!(fs::read(&scene).unwrap(), before);
    let flat = load_prefab(&asset).unwrap().into_flat().unwrap();
    assert!(flat.entities[1]
        .components
        .iter()
        .any(|c| c.component == Velocity::ID));
    save(&mut agent, &scene);
    let plan = preview(&mut agent);
    let mut changed = fs::read(&scene).unwrap();
    changed.push(b'\n');
    fs::write(&scene, &changed).unwrap();
    let rejected = response(&mut agent, "edit.apply", json!({"plan_id":plan["plan_id"]}));
    assert_eq!(rejected["error"]["code"], -32000);
    assert_eq!(fs::read(&scene).unwrap(), changed);
}

#[test]
fn standalone_protocol_structural_apply_adds_and_removes_source_members() {
    let (fixture, _) = prepared();
    let scene = fixture.path("standalone-structural.json");
    let asset_root = std::env::temp_dir().join(format!(
        "xgc-agent-standalone-structural-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&asset_root);
    fs::create_dir_all(&asset_root).unwrap();
    let asset = asset_root.join("pillar.prefab.json");
    fs::copy(fixture.path(PATH), &asset).unwrap();
    let asset = asset.canonicalize().unwrap();
    let mut world = xgc_world::World::new();
    world
        .restore_world_data(&load_world(&fixture.path(FIRST)).unwrap())
        .unwrap();
    for id in [10, 11] {
        let key = world.key(EntityId::from_raw(id)).unwrap();
        world.get_mut::<PrefabInstance>(key).unwrap().source = asset.to_str().unwrap().into();
    }
    xgc_store::save_world(&scene, &world.world_data()).unwrap();
    let mut agent = Agent::new();
    super::load(&mut agent, &scene);

    edit(
        &mut agent,
        Command::Despawn {
            entity: EntityId::from_raw(11),
        },
    );
    let plan = preview(&mut agent);
    let receipt = result(
        &mut agent,
        "edit.apply",
        json!({"plan_id": plan["plan_id"]}),
    );
    assert_eq!(receipt["prefab"]["members"], 1);
    assert_eq!(
        load_prefab(&asset)
            .unwrap()
            .into_flat()
            .unwrap()
            .entities
            .len(),
        1
    );
    save(&mut agent, &scene);

    let mut leaf = EntityData::new(EntityId::from_raw(12));
    leaf.components.push(ComponentData::from_component(&Name {
        value: "new child".into(),
    }));
    leaf.components.push(ComponentData::from_component(&Parent {
        entity: EntityId::from_raw(10),
    }));
    leaf.components
        .push(ComponentData::from_component(&Transform::default()));
    edit(&mut agent, Command::Spawn { data: leaf });
    save(&mut agent, &scene);

    let plan = preview(&mut agent);
    let source_id = plan["preview"][0]["added_source"]
        .as_str()
        .expect("独立协议预览应提供新增来源 ID")
        .parse::<u64>()
        .unwrap();
    let receipt = result(
        &mut agent,
        "edit.apply",
        json!({"plan_id": plan["plan_id"]}),
    );
    assert_eq!(receipt["prefab"]["members"], 2);
    let flat = load_prefab(&asset).unwrap().into_flat().unwrap();
    assert!(flat
        .entities
        .iter()
        .any(|entity| entity.id.raw() == source_id));
    let snapshot = result(&mut agent, "world.snapshot", Json::Null);
    let added = snapshot["data"]["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entity| entity["id"] == "12")
        .unwrap();
    assert!(added["components"]
        .as_array()
        .unwrap()
        .iter()
        .any(|component| component["component"] == PrefabInstance::ID.0));
    save(&mut agent, &scene);
    let updated = fs::read(&scene).unwrap();

    let undo = result(&mut agent, "edit.undo", Json::Null);
    assert!(undo["revision"].is_u64());
    assert_eq!(fs::read(&scene).unwrap(), updated);
    let undone = result(&mut agent, "world.snapshot", Json::Null);
    let added = undone["data"]["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entity| entity["id"] == "12")
        .unwrap();
    assert!(added["components"]
        .as_array()
        .unwrap()
        .iter()
        .all(|component| component["component"] != PrefabInstance::ID.0));
    fs::remove_dir_all(asset_root).unwrap();
}

fn preview(agent: &mut Agent) -> Json {
    result(agent, "edit.plan_prefab_apply", json!({"entity":"10"}))
}

#[test]
fn project_prefab_apply_is_read_only_until_commit_and_does_not_save_the_draft() {
    let (fixture, mut agent) = prepared();
    add_velocity(&mut agent);
    let scene = fixture.path(FIRST);
    let asset = fixture.path(PATH);
    let original = fs::read(&asset).unwrap();
    let saved = fs::read(&scene).unwrap();
    let draft = result(&mut agent, "world.snapshot", Json::Null);
    let plan = result(&mut agent, "edit.plan_prefab_apply", json!({"entity":11}));
    assert_eq!(plan["valid"], true);
    assert_eq!(plan["preview"][0]["source"], GUID);
    assert_eq!(plan["preview"][0]["members"], 2);
    let preview = &plan["preview"][0];
    assert_eq!(preview["asset"], PATH);
    assert_eq!(preview["scene_writes"], json!([]));
    assert_eq!(preview["writes_manifest"], false);
    assert!(preview["changes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["kind"] == "add_component" && row["component"] == "core.velocity"));
    assert_eq!(fs::read(&asset).unwrap(), original);
    assert_eq!(result(&mut agent, "world.snapshot", Json::Null), draft);
    let request = json!({"plan_id":plan["plan_id"],"base_revision":5,"idempotency_key":"asset"});
    let receipt = result(&mut agent, "edit.apply", request.clone());
    assert_eq!(receipt["prefab"]["members"], 2);
    assert_eq!(receipt["revision"], 5);
    assert!(receipt["tx_id"].is_null());
    assert_eq!(fs::read(&scene).unwrap(), saved);
    assert_eq!(fixture.next_id(), 12);
    let updated = fs::read(&asset).unwrap();
    assert_ne!(updated, original);
    let flat = load_prefab(&asset).unwrap().into_flat().unwrap();
    assert!(flat.entities[1]
        .components
        .iter()
        .any(|c| c.component == Velocity::ID));
    result(&mut agent, "edit.undo", Json::Null);
    assert_eq!(result(&mut agent, "edit.apply", request), receipt);
    assert_eq!(fs::read(&asset).unwrap(), updated, "撤销只作用于当前草稿");
    save(&mut agent, &scene);
    assert_eq!(load_world(&scene).unwrap(), agent.world().world_data());
}

#[test]
fn project_prefab_apply_rechecks_disk_references_and_world_revision() {
    for change in ["asset", "scene", "guid", "world", "restore"] {
        let (fixture, mut agent) = prepared();
        add_velocity(&mut agent);
        let asset = fixture.path(PATH);
        let scene = fixture.path(FIRST);
        let plan = preview(&mut agent);
        match change {
            "asset" | "scene" => {
                let path = if change == "asset" { &asset } else { &scene };
                let mut data = fs::read(path).unwrap();
                data.push(b'\n');
                fs::write(path, data).unwrap();
            }
            "guid" => fs::remove_file(fixture.path(&format!("{PATH}.meta"))).unwrap(),
            "world" => {
                result(&mut agent, "edit.undo", Json::Null);
            }
            _ => {
                let snapshot = result(&mut agent, "world.snapshot", Json::Null);
                result(&mut agent, "world.restore", snapshot);
                let error = response(&mut agent, "edit.plan_prefab_apply", json!({"entity":10}));
                assert!(error["error"].is_object());
            }
        }
        let disk = fs::read(&asset).unwrap();
        let saved = fs::read(&scene).unwrap();
        let draft = result(&mut agent, "world.snapshot", Json::Null);
        let rejected = response(&mut agent, "edit.apply", json!({"plan_id":plan["plan_id"]}));
        assert_eq!(rejected["error"]["code"], -32000, "{change}: {rejected}");
        assert_eq!(fs::read(&asset).unwrap(), disk);
        assert_eq!(fs::read(&scene).unwrap(), saved);
        assert_eq!(result(&mut agent, "world.snapshot", Json::Null), draft);
        assert_eq!(fixture.next_id(), 12);
    }
}

#[test]
fn project_prefab_apply_claims_a_leaf_once_and_replays_its_binding() {
    let (fixture, mut agent) = prepared();
    let id = EntityId::from_raw(12);
    let mut data = EntityData::new(id);
    data.components.push(ComponentData::from_component(&Parent {
        entity: EntityId::from_raw(10),
    }));
    data.components
        .push(ComponentData::from_component(&Transform::default()));
    edit(&mut agent, Command::Spawn { data });
    let plan = preview(&mut agent);
    assert_eq!(fixture.next_id(), 13);
    let changes = &plan["preview"][0];
    assert_eq!(changes["writes_manifest"], true);
    assert_eq!(changes["added_source"], "13");
    assert_eq!(changes["last_added_source"], "13");
    assert_eq!(changes["scene_writes"], json!([]));
    assert!(changes["changes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["kind"] == "add_member" && row["source_id"] == "13"));
    let request = json!({"plan_id":plan["plan_id"],"idempotency_key":"leaf"});
    let receipt = result(&mut agent, "edit.apply", request.clone());
    assert_eq!(receipt["prefab"]["members"], 3);
    assert_eq!(receipt["revision"], 6);
    assert!(receipt["tx_id"].is_u64());
    assert_eq!(result(&mut agent, "edit.apply", request), receipt);
    assert_eq!(fixture.next_id(), 14);
    let key = agent.world().key(id).unwrap();
    assert_eq!(
        agent.world().get::<PrefabInstance>(key).unwrap().source_id,
        13
    );
    let before = agent.world().world_data();
    result(&mut agent, "engine.replay", Json::Null);
    assert_eq!(agent.world().world_data(), before);
    save(&mut agent, &fixture.path(FIRST));
    assert_eq!(load_world(&fixture.path(FIRST)).unwrap(), before);
}

#[test]
fn project_prefab_apply_removal_detaches_deleted_sources_even_after_undo_and_replay() {
    let (fixture, mut agent) = prepared();
    let child = EntityId::from_raw(11);
    edit(&mut agent, Command::Despawn { entity: child });
    let plan = preview(&mut agent);
    assert_eq!(
        plan["preview"][0]["scene_writes"],
        json!([{"scene": FIRST, "entities":["11"]}])
    );
    let receipt = result(&mut agent, "edit.apply", json!({"plan_id":plan["plan_id"]}));
    assert_eq!(receipt["prefab"]["members"], 1);
    let saved = load_world(&fixture.path(FIRST)).unwrap();
    let row = saved.entities.iter().find(|e| e.id == child).unwrap();
    assert!(row
        .components
        .iter()
        .all(|c| c.component != PrefabInstance::ID));
    result(&mut agent, "edit.undo", Json::Null);
    let key = agent.world().key(child).unwrap();
    assert!(agent.world().get::<PrefabInstance>(key).is_none());
    let after = agent.world().world_data();
    result(&mut agent, "engine.replay", Json::Null);
    assert_eq!(agent.world().world_data(), after);
    save(&mut agent, &fixture.path(FIRST));
    assert_eq!(load_world(&fixture.path(FIRST)).unwrap(), after);
}

#[test]
fn project_prefab_apply_detaches_sibling_instances_without_reusing_stale_plans() {
    let (fixture, mut agent) = prepared();
    let place = result(
        &mut agent,
        "edit.plan_prefab_instantiate",
        json!({"prefab":PATH}),
    );
    result(
        &mut agent,
        "edit.apply",
        json!({"plan_id":place["plan_id"]}),
    );
    let path = fixture.path(FIRST);
    save(&mut agent, &path);
    edit(
        &mut agent,
        Command::Despawn {
            entity: EntityId::from_raw(11),
        },
    );
    let stale = result(
        &mut agent,
        "edit.plan_prefab_revert",
        json!({"entity":"12"}),
    );
    let plan = preview(&mut agent);
    assert_eq!(
        plan["preview"][0]["scene_writes"],
        json!([{"scene": FIRST, "entities":["11","13"]}])
    );
    let receipt = result(&mut agent, "edit.apply", json!({"plan_id":plan["plan_id"]}));
    assert_eq!(receipt["revision"], stale["base_revision"]);
    let key = agent.world().key(EntityId::from_raw(13)).unwrap();
    assert!(agent.world().get::<PrefabInstance>(key).is_none());
    let detached = agent.world().world_data();
    let error = response(
        &mut agent,
        "edit.apply",
        json!({"plan_id":stale["plan_id"]}),
    );
    assert_eq!(error["error"]["code"], -32000);
    edit(
        &mut agent,
        Command::AddComponent {
            entity: EntityId::from_raw(13),
            component: ComponentData::from_component(&Velocity::default()),
        },
    );
    let edited = agent.world().world_data();
    assert_ne!(edited, detached);
    let disk = fs::read(fixture.path(PATH)).unwrap();
    result(&mut agent, "engine.replay", Json::Null);
    assert_eq!(agent.world().world_data(), edited);
    assert_eq!(fs::read(fixture.path(PATH)).unwrap(), disk);
    save(&mut agent, &path);
    assert_eq!(load_world(&path).unwrap(), edited);
}
