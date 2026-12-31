//! 用真实协议请求验证项目编辑与独立世界快照的边界。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value as Json};
#[path = "project_authoring/composition.rs"]
mod composition;
#[path = "project_authoring/model.rs"]
mod model;
use xgc_agent::Agent;
use xgc_base::EntityId;
use xgc_store::{
    encode_prefab, load_project, load_world, save_prefab, save_project, save_world,
    PrefabDefinition, ProjectContent, ProjectManifest,
};
use xgc_world::{EntityData, WorldData};

const FIRST: &str = "scenes/a.json";
const SECOND: &str = "scenes/b.json";

#[path = "project_authoring/prefab_placement.rs"]
mod prefab_placement;

#[path = "project_authoring/prefab_revert.rs"]
mod prefab_revert;

#[path = "project_authoring/prefab_apply.rs"]
mod prefab_apply;

#[path = "project_authoring/transform.rs"]
mod transform;

#[test]
fn project_spawn_claims_are_unique_across_connections() {
    let fixture = Project::new();
    let (first_path, second_path) = (fixture.path(FIRST), fixture.path(SECOND));
    let mut first = Agent::new();
    let mut second = Agent::new();
    let first_load = load(&mut first, &first_path);
    let second_load = load(&mut second, &second_path);
    let first_plan = spawn(&mut first, 10);
    let second_plan = spawn(&mut second, 10);
    let params = json!({"plan_id": first_plan, "base_revision": 3, "idempotency_key": "first"});
    let receipt = result(&mut first, "edit.apply", params.clone());
    let prior = result(&mut second, "world.digest", Json::Null);
    let conflict = response(&mut second, "edit.apply", json!({"plan_id": second_plan}));
    assert_eq!(conflict["error"]["code"], -32000, "{conflict}");
    assert!(conflict["error"]["message"]
        .as_str()
        .unwrap()
        .contains("11"));
    assert_eq!(result(&mut second, "world.digest", Json::Null), prior);
    assert_eq!(
        result(&mut second, "engine.history", Json::Null)["count"],
        0
    );
    assert_eq!(first_load["next_entity_id"], "10");
    assert_eq!(second_load["next_entity_id"], "10");
    assert_eq!(fixture.next_id(), 11);
    assert_eq!(result(&mut first, "edit.apply", params), receipt);
    assert_eq!(fixture.next_id(), 11);

    let retry = spawn(&mut second, 11);
    let second_receipt = result(&mut second, "edit.apply", json!({"plan_id": retry}));
    assert_eq!(fixture.next_id(), 12);
    assert_eq!(receipt["revision"], 4);
    assert_eq!(second_receipt["revision"], 4);
    assert_eq!(ids_on_disk(&first_path), [1]);
    assert_eq!(ids_on_disk(&second_path), [2]);
    save(&mut first, &first_path);
    save(&mut second, &second_path);
    assert_eq!(ids_on_disk(&first_path), [1, 10]);
    assert_eq!(ids_on_disk(&second_path), [2, 11]);
    assert_eq!(load(&mut Agent::new(), &first_path)["next_entity_id"], "12");
}

#[test]
fn project_scene_save_checks_the_loaded_document_and_baseline() {
    let fixture = Project::new();
    let (first_path, second_path) = (fixture.path(FIRST), fixture.path(SECOND));
    let mut first = Agent::new();
    let mut stale = Agent::new();
    load(&mut first, &first_path);
    load(&mut stale, &first_path);
    let plan = spawn(&mut first, 10);
    result(&mut first, "edit.apply", json!({"plan_id": plan}));
    save(&mut first, &first_path);
    let saved = std::fs::read(&first_path).unwrap();
    let other = std::fs::read(&second_path).unwrap();
    for (agent, path) in [(&mut stale, &first_path), (&mut first, &second_path)] {
        let error = response(agent, "world.save", json!({"path": path}));
        assert_eq!(error["error"]["code"], -32000, "{error}");
    }
    assert_eq!(std::fs::read(&second_path).unwrap(), other);

    let detached = fixture.path("draft.json");
    let snapshot = result(&mut first, "world.snapshot", Json::Null);
    result(
        &mut first,
        "world.restore",
        json!({"data": snapshot["data"]}),
    );
    let error = response(&mut first, "world.save", json!({"path": first_path}));
    assert_eq!(error["error"]["code"], -32000, "{error}");
    assert_eq!(std::fs::read(&first_path).unwrap(), saved);
    save(&mut first, &detached);
    assert_eq!(ids_on_disk(&detached), [1, 10]);
    assert_eq!(fixture.next_id(), 11);
}

#[test]
fn project_claims_stay_issued_after_undo_and_replay() {
    let fixture = Project::new();
    let path = fixture.path(FIRST);
    let mut agent = Agent::new();
    let initial = load(&mut agent, &path);
    assert_eq!(initial["next_entity_id"], "10");
    let old_plan = spawn(&mut agent, 30);
    let first = spawn(&mut agent, 12);
    result(&mut agent, "edit.apply", json!({"plan_id": first}));
    assert_eq!(fixture.next_id(), 13);
    let rejected = response(&mut agent, "edit.apply", json!({"plan_id": old_plan}));
    assert_eq!(rejected["error"]["code"], -32000);
    assert_eq!(fixture.next_id(), 13);

    let undo = result(&mut agent, "edit.undo", Json::Null);
    assert_eq!(undo["revision"], 5);
    let replay = result(&mut agent, "engine.replay", Json::Null);
    assert_eq!(replay["revision"], 5);
    assert_eq!(replay["entities"], 1);
    let reused = spawn(&mut agent, 12);
    let rejected = response(&mut agent, "edit.apply", json!({"plan_id": reused}));
    assert_eq!(rejected["error"]["code"], -32000);
    assert_eq!(fixture.next_id(), 13);
    save(&mut agent, &path);
    assert_eq!(ids_on_disk(&path), [1]);
}

#[test]
fn project_scene_save_rejects_a_removed_file_or_registration() {
    let fixture = Project::new();
    let path = fixture.path(SECOND);
    let mut author = Agent::new();
    load(&mut author, &path);
    let baseline = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let removed = response(&mut author, "world.save", json!({"path": path}));
    assert_eq!(removed["error"]["code"], -32000);
    assert!(!path.exists());

    std::fs::write(&path, &baseline).unwrap();
    let manifest_path = fixture.path("project.xgc");
    let mut manifest = load_project(&manifest_path).unwrap();
    manifest
        .scene_catalog
        .files
        .retain(|file| file.world != SECOND);
    save_project(&manifest_path, &manifest).unwrap();
    let plan = spawn(&mut author, 12);
    let unregistered = response(&mut author, "edit.apply", json!({"plan_id": plan}));
    assert_eq!(unregistered["error"]["code"], -32000);
    assert_eq!(fixture.next_id(), 10);
    let unregistered = response(&mut author, "world.save", json!({"path": path}));
    assert_eq!(unregistered["error"]["code"], -32000);
    assert_eq!(std::fs::read(&path).unwrap(), baseline);
}

#[test]
fn world_load_recovers_an_interrupted_prefab_apply_before_editing() {
    let fixture = Project::new();
    let scene = fixture.path(FIRST);
    let other = fixture.path(SECOND);
    let prefab_name = "Prefabs/root.prefab.json";
    let prefab = fixture.path(prefab_name);
    let original_scene = std::fs::read_to_string(&scene).unwrap();
    let original_other = std::fs::read(&other).unwrap();
    let data = WorldData {
        revision: 3,
        next_id: 10,
        entities: vec![EntityData::new(EntityId::from_raw(3))],
        ..WorldData::default()
    };
    let applied_prefab = String::from_utf8(
        encode_prefab(&PrefabDefinition::Flat {
            world: WorldData {
                revision: 4,
                ..data.clone()
            },
        })
        .unwrap(),
    )
    .unwrap();
    save_prefab(&prefab, &PrefabDefinition::Flat { world: data }).unwrap();
    let original_prefab = std::fs::read_to_string(&prefab).unwrap();
    let mut scene_envelope: Json = serde_json::from_str(&original_scene).unwrap();
    scene_envelope["payload"]["revision"] = json!(4);
    let applied_scene = scene_envelope.to_string();
    let journal = fixture.path(".xgc-prefab-apply.pending");
    let format_version = serde_json::from_str::<Json>(&original_scene).unwrap();
    let pending = json!({
        "format_version": format_version["format_version"],
        "kind": "prefab_apply",
        "payload": {
            "prefab": {"relative": prefab_name, "original": original_prefab, "applied": applied_prefab},
            "scenes": [{"relative": FIRST, "original": original_scene, "applied": applied_scene}]
        }
    });
    std::fs::write(&journal, pending.to_string()).unwrap();
    std::fs::write(&prefab, applied_prefab).unwrap();
    std::fs::write(&scene, applied_scene).unwrap();

    let mut agent = Agent::new();
    load(&mut agent, &scene);
    assert_eq!(
        result(&mut agent, "world.digest", Json::Null)["revision"],
        3
    );
    assert!(!journal.exists());
    assert_eq!(std::fs::read_to_string(&scene).unwrap(), original_scene);
    assert_eq!(std::fs::read_to_string(&prefab).unwrap(), original_prefab);
    assert_eq!(std::fs::read(&other).unwrap(), original_other);

    let plan = spawn(&mut agent, 10);
    result(&mut agent, "edit.apply", json!({"plan_id": plan}));
    save(&mut agent, &scene);
    assert_eq!(ids_on_disk(&scene), [1, 10]);
}

#[test]
fn field_revert_plan_uses_variant_guid_and_project_duplicate_checks() {
    use xgc_world::{Component, ComponentData, Name, PrefabFieldOverride, PrefabInstance, Value};

    let fixture = Project::new();
    let base = fixture.path("Prefabs/base.prefab.json");
    let variant = fixture.path("Prefabs/variant.prefab.json");
    let base_guid = "0123456789abcdef0123456789abcdef";
    let variant_guid = "fedcba9876543210fedcba9876543210";
    let source = format!("guid://{variant_guid}");
    let source_id = EntityId::from_raw(4);
    let mut asset = EntityData::new(source_id);
    asset.components.push(ComponentData::from_component(&Name {
        value: "base".into(),
    }));
    save_prefab(
        &base,
        &PrefabDefinition::Flat {
            world: WorldData {
                next_id: 5,
                entities: vec![asset],
                ..WorldData::default()
            },
        },
    )
    .unwrap();
    let definition = PrefabDefinition::Variant {
        structure: vec![],
        base: format!("guid://{base_guid}"),
        overrides: vec![PrefabFieldOverride {
            source_id,
            component: Name::ID,
            field_path: "value".into(),
            value: Value::String("variant".into()),
        }],
    };
    save_prefab(&variant, &definition).unwrap();
    std::fs::write(
        fixture.path("Prefabs/base.prefab.json.meta"),
        format!("(guid: \"{base_guid}\")"),
    )
    .unwrap();
    std::fs::write(
        fixture.path("Prefabs/variant.prefab.json.meta"),
        format!("(guid: \"{variant_guid}\")"),
    )
    .unwrap();
    let path = fixture.path(FIRST);
    let mut scene = load_world(&path).unwrap();
    scene.entities[0].components = vec![
        ComponentData::from_component(&Name {
            value: "draft".into(),
        }),
        ComponentData::from_component(&PrefabInstance {
            source,
            source_id: source_id.raw(),
            root: true,
        }),
    ];
    save_world(&path, &scene).unwrap();
    let mut agent = Agent::new();
    load(&mut agent, &path);
    let request = json!({"entity": "1", "component": Name::ID.0, "field": "value"});
    let plan = result(&mut agent, "edit.plan_prefab_field_revert", request.clone());
    assert_eq!(
        plan["preview"][0]["after"],
        json!(Value::String("variant".into()))
    );
    let draft = result(&mut agent, "world.snapshot", Json::Null);
    // 写回过期计划不能采用刚读到的新值，也不能继续写入预览时的旧值。
    let mut updated = xgc_store::load_prefab(&variant).unwrap();
    let PrefabDefinition::Variant { overrides, .. } = &mut updated else {
        unreachable!()
    };
    overrides[0].value = Value::String("changed".into());
    save_prefab(&variant, &updated).unwrap();
    let stale = response(&mut agent, "edit.apply", json!({"plan_id":plan["plan_id"]}));
    assert!(
        stale["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("重新")),
        "{stale}"
    );
    assert_eq!(result(&mut agent, "world.snapshot", Json::Null), draft);
    let retry = result(&mut agent, "edit.plan_prefab_field_revert", request.clone());
    assert_eq!(
        retry["preview"][0]["after"],
        json!(Value::String("changed".into()))
    );
    let duplicate = fixture.path("Prefabs/duplicate.prefab.json");
    save_prefab(&duplicate, &definition).unwrap();
    std::fs::write(
        fixture.path("Prefabs/duplicate.prefab.json.meta"),
        format!("(guid: \"{variant_guid}\")"),
    )
    .unwrap();
    let stale = response(
        &mut agent,
        "edit.apply",
        json!({"plan_id":retry["plan_id"]}),
    );
    assert!(
        stale["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("重复")),
        "{stale}"
    );
    let error = response(&mut agent, "edit.plan_prefab_field_revert", request);
    assert!(
        error["error"]["message"].as_str().unwrap().contains("重复"),
        "{error}"
    );
    assert_eq!(result(&mut agent, "world.snapshot", Json::Null), draft);
    assert_eq!(result(&mut agent, "engine.history", Json::Null)["count"], 0);
    assert_eq!(fixture.next_id(), 10);
}

fn response(agent: &mut Agent, method: &str, params: Json) -> Json {
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let line = agent.handle_line(&request.to_string()).unwrap();
    serde_json::from_str(&line).unwrap()
}

fn result(agent: &mut Agent, method: &str, params: Json) -> Json {
    let response = response(agent, method, params);
    assert!(response.get("error").is_none(), "{method}: {response}");
    response["result"].clone()
}

fn load(agent: &mut Agent, path: &Path) -> Json {
    result(agent, "world.load", json!({"path": path}))
}

fn save(agent: &mut Agent, path: &Path) -> Json {
    result(agent, "world.save", json!({"path": path}))
}

fn spawn(agent: &mut Agent, id: u64) -> Json {
    let plan = result(
        agent,
        "edit.plan",
        json!({"commands": [{"Spawn": {"data": {
            "id": id.to_string(), "revision": 0, "components": []
        }}}]}),
    );
    assert_eq!(plan["valid"], true, "{plan}");
    plan["plan_id"].clone()
}

fn ids_on_disk(path: &Path) -> Vec<u64> {
    load_world(path)
        .unwrap()
        .entities
        .iter()
        .map(|data| data.id.raw())
        .collect()
}

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let fixture = Self(std::env::temp_dir().join(format!(
            "xgc-agent-project-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        for (index, relative) in [(1, FIRST), (2, SECOND)] {
            save_world(
                &fixture.path(relative),
                &WorldData {
                    revision: 3,
                    next_id: 10,
                    environment: Default::default(),
                    entities: vec![EntityData::new(EntityId::from_raw(index))],
                },
            )
            .unwrap();
        }
        let manifest = ProjectManifest {
            format_version: xgc_store::PROJECT_FORMAT_VERSION,
            game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
            native_plugins: Vec::new(),
            next_entity_id: 10,
            name: "Agent 两场景事务".into(),
            scene_catalog: xgc_base::scene_catalog::SceneCatalog::from_world_paths(
                FIRST,
                [FIRST, SECOND],
            ),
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
        };
        save_project(&fixture.path("project.xgc"), &manifest).unwrap();
        fixture
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    fn next_id(&self) -> u64 {
        load_project(&self.path("project.xgc"))
            .unwrap()
            .next_entity_id
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn material_plan_save_cannot_overwrite_another_author_or_an_occupied_snapshot() {
    let fixture = Project::new();
    let source = fixture.path("single.json");
    let spare = fixture.path("occupied.json");
    let mut first = Agent::new();
    let mut second = Agent::new();
    save_world(&source, &load_world(&fixture.path(FIRST)).unwrap()).unwrap();
    std::fs::write(&spare, b"reserved").unwrap();
    load(&mut first, &source);
    load(&mut second, &source);
    for (who, id) in [(&mut first, 3), (&mut second, 4)] {
        let plan = spawn(who, id);
        result(who, "edit.apply", json!({"plan_id":plan}));
    }
    save(&mut first, &source);
    assert_eq!(ids_on_disk(&source), [1, 3]);
    let draft = result(&mut second, "world.snapshot", Json::Null);
    let stale = response(&mut second, "world.save", json!({"path":source}));
    assert_eq!(stale["error"]["code"], -32000, "过期快照被写回 {stale}");
    assert_eq!(ids_on_disk(&source), [1, 3]);
    assert_eq!(
        response(&mut second, "world.save", json!({"path":spare}))["error"]["code"],
        -32000
    );
    assert_eq!(std::fs::read(&spare).unwrap(), b"reserved");
    assert_eq!(result(&mut second, "world.snapshot", Json::Null), draft);
    let recovered = fixture.path("recovered.json");
    save(&mut second, &recovered);
    assert_eq!(ids_on_disk(&recovered), [1, 4]);
    std::fs::remove_file(&source).unwrap();
    let missing = response(&mut first, "world.save", json!({"path":source}));
    assert_eq!(missing["error"]["code"], -32000);
    assert!(!source.exists());
}

#[test]
fn material_plan_preview_follows_commands_in_order() {
    use xgc_world::{Command, Component, Material, Value, World};
    let fixture = Project::new();
    let path = fixture.path("materials.json");
    let mut world = World::new();
    let key = world.spawn((Material {
        roughness: 0.25,
        ..Default::default()
    },));
    let id = world.entity(key).unwrap();
    save_world(&path, &world.world_data()).unwrap();
    let mut agent = Agent::new();
    load(&mut agent, &path);
    let set = |value| Command::SetField {
        entity: id,
        component: Material::ID,
        field: "roughness".into(),
        value: Value::F64(value),
    };
    let plan = result(
        &mut agent,
        "edit.plan",
        json!({"commands":[set(0.5),set(0.75)]}),
    );
    assert_eq!(plan["valid"], true, "{plan}");
    let rows = &plan["preview"];
    assert_eq!(rows[0]["before"], json!(Value::F64(0.25)));
    assert_eq!(rows[0]["after"], json!(Value::F64(0.5)));
    assert_eq!(rows[1]["before"], rows[0]["after"]);
    assert_eq!(rows[1]["after"], json!(Value::F64(0.75)));
    assert_eq!(plan["writes"]["scene"], false);
    assert_eq!(plan["writes"]["project"], false);
    assert_eq!(plan["writes"]["undoable"], true);
}
#[test]
fn material_plan_read_only_load_and_review_leave_no_lock() {
    let fixture = Project::new();
    let lock = fixture.path(".xgc-project.lock");
    if lock.exists() {
        std::fs::remove_file(&lock).unwrap();
    }
    let mut author = Agent::new();
    load(&mut author, &fixture.path(FIRST));
    result(&mut author, "world.digest", Json::Null);
    assert!(!lock.exists(), "纯读取不应新增项目文件");
    let plan = result(
        &mut author,
        "edit.plan",
        json!({"commands":[xgc_world::Command::Spawn{data:EntityData::new(EntityId::from_raw(10))}]}),
    );
    assert_eq!(plan["writes"]["project"], true);
    assert_eq!(fixture.next_id(), 10);
    assert!(!lock.exists());
}
