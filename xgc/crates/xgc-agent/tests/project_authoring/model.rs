//! 模型字段预览和提交须读取相同的资产，不能拿能解析的预制体替代模型检查。
use super::{
    load, load_world, response, result, save_prefab, save_world, Agent, EntityData, EntityId, Json,
    PrefabDefinition, Project, WorldData, FIRST,
};
use serde_json::json;
use std::fs;
use xgc_world::{Component, ComponentData, LodGroup, LodLevel, MeshRenderer, PrefabInstance};

const SOURCE: &str = "Prefabs/binding.prefab.json";
const PLAN: &str = "edit.plan_prefab_field_revert";
const CUBE: &str = "builtin://cube";
const BOX: &str = "Resources/Box.glb";
const GUID: &str = "guid://43b41a2008432f77ca7fbca93854f890";

fn component(lod: bool, model: &str) -> ComponentData {
    if lod {
        ComponentData::from_component(&LodGroup {
            levels: vec![LodLevel {
                model: model.into(),
                max_distance: 8.0,
            }],
        })
    } else {
        ComponentData::from_component(&MeshRenderer {
            model: model.into(),
        })
    }
}

fn source(p: &Project, lod: bool, model: &str) {
    let mut row = EntityData::new(EntityId::from_raw(4));
    row.components.push(component(lod, model));
    save_prefab(
        &p.path(SOURCE),
        &PrefabDefinition::Flat {
            world: WorldData {
                next_id: 5,
                entities: vec![row],
                ..WorldData::default()
            },
        },
    )
    .unwrap();
}

fn setup(lod: bool, model: &str) -> (Project, Agent<'static>, Json) {
    let p = Project::new();
    source(&p, lod, model);
    let mut world = load_world(&p.path(FIRST)).unwrap();
    world.entities[0].components = vec![
        component(lod, CUBE),
        ComponentData::from_component(&PrefabInstance {
            source: SOURCE.into(),
            source_id: 4,
            root: true,
        }),
    ];
    save_world(&p.path(FIRST), &world).unwrap();
    fs::create_dir_all(p.path("Resources")).unwrap();
    for name in [
        "Box.glb",
        "Box.glb.meta",
        "Fox.gltf",
        "Fox.bin",
        "Texture.png",
    ] {
        fs::copy(
            format!("../../../projects/XGame/Resources/{name}"),
            p.path(&format!("Resources/{name}")),
        )
        .unwrap();
    }
    let mut agent = Agent::new();
    load(&mut agent, &p.path(FIRST));
    let (id, field) = if lod {
        (LodGroup::ID, "levels[0].model")
    } else {
        (MeshRenderer::ID, "model")
    };
    (
        p,
        agent,
        json!({"entity":"1","component":id.0,"field":field}),
    )
}

#[test]
fn model_rejects_invisible_broken_or_unknown_source_and_recovers() {
    for lod in [true, false] {
        let (p, mut a, params) = setup(lod, "builtin://missing");
        let before = result(&mut a, "world.snapshot", Json::Null);
        fs::write(p.path("Resources/invalid.glb"), b"broken").unwrap();
        fs::copy(p.path(BOX), p.path("Resources/.hidden.glb")).unwrap();
        for path in [
            "builtin://missing",
            "Resources/missing.glb",
            "Resources/invalid.glb",
            "Resources/.hidden.glb",
            "Resources/Texture.png",
            "../Box.glb",
        ] {
            source(&p, lod, path);
            let error = response(&mut a, PLAN, params.clone());
            assert!(
                error["error"]["message"].is_string(),
                "{lod} {path} {error}"
            );
            assert_eq!(result(&mut a, "world.snapshot", Json::Null), before);
        }
        source(&p, lod, GUID);
        let fixed = result(&mut a, PLAN, params);
        assert_eq!(fixed["preview"][0]["after"]["value"], GUID);
        result(&mut a, "edit.apply", json!({"plan_id":fixed["plan_id"]}));
        assert_eq!(result(&mut a, "engine.history", Json::Null)["count"], 1);
    }
}

#[test]
fn model_rechecks_duplicate_guid_after_preview() {
    let (p, mut a, params) = setup(true, GUID);
    let plan = result(&mut a, PLAN, params.clone());
    fs::copy(p.path(BOX), p.path("Resources/Other.glb")).unwrap();
    fs::copy(
        p.path("Resources/Box.glb.meta"),
        p.path("Resources/Other.glb.meta"),
    )
    .unwrap();
    let rejected = response(&mut a, "edit.apply", json!({"plan_id":plan["plan_id"]}));
    assert!(rejected["error"]["message"].is_string(), "{rejected}");
    assert!(response(&mut a, PLAN, params.clone())["error"]["message"].is_string());
    fs::rename(p.path("Resources/Other.glb.meta"), p.path("duplicate.txt")).unwrap();
    assert_eq!(result(&mut a, PLAN, params)["valid"], true);
}

#[test]
fn model_rechecks_dependencies_and_content_without_mutating_the_scene() {
    for (target, asset) in [(GUID, BOX), ("Resources/Fox.gltf", "Resources/Fox.bin")] {
        let (p, mut a, params) = setup(true, target);
        let file = p.path(asset);
        let bytes = fs::read(&file).unwrap();
        let snapshot = result(&mut a, "world.snapshot", Json::Null);
        let history = result(&mut a, "engine.history", Json::Null);
        let saved = fs::read(p.path(FIRST)).unwrap();
        for variant in [0, 1, 2] {
            let plan = result(&mut a, PLAN, params.clone());
            match variant {
                0 => fs::rename(&file, p.path("offline")).unwrap(),
                1 => fs::write(&file, b"broken").unwrap(),
                _ => {
                    let mut other = bytes.clone();
                    let offset = if asset == BOX {
                        28 + u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize
                    } else {
                        0
                    };
                    other[offset] ^= 1;
                    fs::write(&file, other).unwrap();
                }
            }
            let rejected = response(&mut a, "edit.apply", json!({"plan_id":plan["plan_id"]}));
            assert!(
                rejected["error"]["message"].is_string(),
                "{asset} {variant} {rejected}"
            );
            assert_eq!(result(&mut a, "world.snapshot", Json::Null), snapshot);
            assert_eq!(result(&mut a, "engine.history", Json::Null), history);
            assert_eq!(fs::read(p.path(FIRST)).unwrap(), saved);
            fs::write(&file, &bytes).unwrap();
        }
        let plan = result(&mut a, PLAN, params);
        let apply = json!({"plan_id":plan["plan_id"],"idempotency_key":"repaired"});
        let receipt = result(&mut a, "edit.apply", apply.clone());
        assert_eq!(result(&mut a, "edit.apply", apply), receipt);
        assert_eq!(result(&mut a, "engine.history", Json::Null)["count"], 1);
    }
}
