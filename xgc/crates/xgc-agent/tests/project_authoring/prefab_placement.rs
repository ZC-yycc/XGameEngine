use serde_json::{json, Value as Json};
use xgc_agent::Agent;
use xgc_store::{save_prefab, PrefabDefinition};
use xgc_world::{GlobalTransform, Name, Parent, Transform, World};

use super::{load, response, result, Project, FIRST, SECOND};

const PATH: &str = "Prefabs/root.prefab.json";
const GUID: &str = "guid://0123456789abcdef0123456789abcdef";

fn asset(fixture: &Project, child_position: [f32; 3]) {
    let mut asset = World::new();
    let root = asset.spawn((
        Name {
            value: "root".into(),
        },
        Transform::default(),
        GlobalTransform::default(),
    ));
    asset.spawn((
        Parent {
            entity: asset.entity(root).unwrap(),
        },
        Transform {
            position: child_position,
            ..Transform::default()
        },
        GlobalTransform::default(),
    ));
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

fn request(prefab: &str) -> Json {
    json!({"prefab": prefab, "position": [7, 2, -4]})
}

fn plan(agent: &mut Agent<'_>, prefab: &str) -> Json {
    result(agent, "edit.plan_prefab_instantiate", request(prefab))
}

#[test]
fn prefab_plan_is_read_only_and_allocates_once_on_apply() {
    let fixture = Project::new();
    asset(&fixture, [1.0, 2.0, 3.0]);
    let path = fixture.path(FIRST);
    let scene = std::fs::read(&path).unwrap();
    let mut agent = Agent::new();
    load(&mut agent, &path);
    let baseline = result(&mut agent, "world.snapshot", Json::Null);
    let by_path = plan(&mut agent, PATH);
    let by_guid = plan(&mut agent, GUID);
    assert_eq!(by_path["preview"], by_guid["preview"]);
    assert_eq!(by_guid["valid"], true);
    assert_eq!(by_guid["base_revision"], 3);
    assert_eq!(by_guid["commands"], 2);
    assert_eq!(by_guid["root"], "10");
    assert_eq!(result(&mut agent, "world.snapshot", Json::Null), baseline);
    assert_eq!(fixture.next_id(), 10);
    assert_eq!(std::fs::read(&path).unwrap(), scene);

    let apply = json!({"plan_id": by_guid["plan_id"], "idempotency_key": "place-root"});
    let receipt = result(&mut agent, "edit.apply", apply.clone());
    assert_eq!(receipt["revision"], 4);
    assert_eq!(receipt["inverse"].as_array().unwrap().len(), 2);
    assert_eq!(result(&mut agent, "edit.apply", apply), receipt);
    assert_eq!(fixture.next_id(), 12);
    assert_eq!(result(&mut agent, "engine.history", Json::Null)["count"], 1);
    assert_eq!(std::fs::read(&path).unwrap(), scene);

    let rollback = result(&mut agent, "edit.undo", Json::Null);
    assert_eq!(rollback["revision"], 5);
    let after = result(&mut agent, "world.snapshot", Json::Null);
    assert_eq!(after["data"]["entities"], baseline["data"]["entities"]);
    assert_eq!(fixture.next_id(), 12);
}

#[test]
fn prefab_placement_rejects_nonfinite_derived_child() {
    let fixture = Project::new();
    asset(&fixture, [f32::MAX, 0.0, 0.0]);
    let mut agent = Agent::new();
    load(&mut agent, &fixture.path(FIRST));
    let before = result(&mut agent, "world.snapshot", Json::Null);
    let rejected = response(
        &mut agent,
        "edit.plan_prefab_instantiate",
        json!({"prefab": PATH, "position": [f32::MAX, 0.0, 0.0]}),
    );
    assert_eq!(rejected["error"]["code"], -32000, "{rejected}");
    assert!(rejected["error"]["message"]
        .as_str()
        .unwrap()
        .contains("全局变换超出有限范围"));
    assert_eq!(result(&mut agent, "world.snapshot", Json::Null), before);
    assert_eq!(fixture.next_id(), 10);
}

#[test]
fn prefab_plans_can_retry_after_a_project_id_conflict() {
    let fixture = Project::new();
    asset(&fixture, [1.0, 2.0, 3.0]);
    let mut first = Agent::new();
    let mut second = Agent::new();
    load(&mut first, &fixture.path(FIRST));
    load(&mut second, &fixture.path(SECOND));
    let first_plan = plan(&mut first, PATH);
    let stale = plan(&mut second, PATH);
    result(
        &mut first,
        "edit.apply",
        json!({"plan_id": first_plan["plan_id"]}),
    );
    let baseline = result(&mut second, "world.snapshot", Json::Null);
    let rejected = response(
        &mut second,
        "edit.apply",
        json!({"plan_id": stale["plan_id"]}),
    );
    assert_eq!(rejected["error"]["code"], -32000);
    assert_eq!(result(&mut second, "world.snapshot", Json::Null), baseline);
    assert_eq!(
        result(&mut second, "engine.history", Json::Null)["count"],
        0
    );
    assert_eq!(fixture.next_id(), 12);
    let retry = plan(&mut second, PATH);
    assert_eq!(retry["root"], "12");
    result(
        &mut second,
        "edit.apply",
        json!({"plan_id": retry["plan_id"]}),
    );
    assert_eq!(fixture.next_id(), 14);
}
