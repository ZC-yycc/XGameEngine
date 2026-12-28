//! 每次直接读取仓库中的原生数据，避免测试依赖已准备的本机项目和可执行插件。

use std::path::{Path, PathBuf};
use xgc_render::load_model;
use xgc_script::ScriptRuntime;
use xgc_sim::Simulation;
use xgc_store::{load_prefab, load_world};
use xgc_world::{Camera, Component, GlobalTransform, MeshRenderer, Script, Value, World};

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame")
}

#[test]
fn showcase_has_a_camera_and_deterministic_guid_models() {
    let root = sample();
    let data = load_world(&root.join("scenes/showcase.json")).unwrap();
    assert_eq!(data.entities.len(), 24);
    let camera = data
        .entities
        .iter()
        .find(|entity| {
            entity.components.iter().any(|component| {
                component.component == Camera::ID && {
                    component
                        .fields
                        .iter()
                        .any(|(name, value)| name == "active" && *value == Value::Bool(true))
                }
            })
        })
        .expect("showcase 应有 active 相机");
    let global = camera
        .components
        .iter()
        .find(|component| component.component == GlobalTransform::ID)
        .expect("相机应有 GlobalTransform");
    assert_eq!(global.fields.len(), 3, "GlobalTransform 必须带真实变换");
    let position = global
        .fields
        .iter()
        .find(|(name, _)| name == "position")
        .map(|(_, value)| value.clone());
    assert!(matches!(position, Some(Value::Vec3(_))));

    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    let mut simulation = Simulation::new(world);
    for _ in 0..60 {
        simulation.step(Vec::new()).unwrap();
    }
    let world = simulation.world();
    assert_ne!(world.len(), 0);
    let first_hash = world.state_hash();
    assert_ne!(first_hash, 0);

    let mut replay_world = World::new();
    replay_world.restore_world_data(&data).unwrap();
    let mut replay = Simulation::new(replay_world);
    for _ in 0..60 {
        replay.step(Vec::new()).unwrap();
    }
    assert_eq!(
        replay.world().state_hash(),
        first_hash,
        "同一场景重放应确定"
    );

    let catalog = xgc_asset::scan(&root).unwrap();
    let mut models = 0;
    for entity in &data.entities {
        for component in &entity.components {
            if component.component != MeshRenderer::ID {
                continue;
            }
            let Some(Value::String(model)) = component
                .fields
                .iter()
                .find(|(name, _)| name == "model")
                .map(|(_, value)| value)
            else {
                continue;
            };
            if model.starts_with("guid://") {
                let path = catalog.resolve_unique(model).unwrap();
                assert!(!load_model(path).unwrap().positions.is_empty());
                models += 1;
            }
        }
    }
    assert!(models > 0, "showcase 应有 GUID 网格");
}

#[test]
fn character_scene_scripts_resolve_and_load() {
    let root = sample();
    let data = load_world(&root.join("scenes/character.json")).unwrap();
    let scripts = data
        .entities
        .iter()
        .flat_map(|entity| &entity.components)
        .filter(|component| component.component == Script::ID)
        .count();
    assert_eq!(scripts, 2);
    let catalog = xgc_asset::scan(&root).unwrap();
    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    let mut simulation = Simulation::new(world);
    let mut runtime = ScriptRuntime::with_catalog(&root, catalog);
    for _ in 0..30 {
        simulation
            .step_with(Vec::new(), |world| runtime.run_frame(world, 1.0 / 60.0))
            .unwrap();
    }
    assert_eq!(runtime.entity_count(), scripts);
}

#[test]
fn pillar_prefab_loads_as_a_complete_hierarchy() {
    let data = load_prefab(&sample().join("Prefabs/Pillar.prefab.json"))
        .unwrap()
        .into_flat()
        .unwrap();
    assert_eq!(data.entities.len(), 3);
    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    let mut simulation = Simulation::new(world);
    simulation.step(Vec::new()).unwrap();
}
