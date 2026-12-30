//! 开场和切场复用同一个模型缓存。只为实际使用状态机的模型读取时长。
use std::collections::{BTreeMap, BTreeSet};
use xgc_render::MeshCache;
use xgc_sim::Simulation;
use xgc_world::{AnimationState, Animator};

pub(super) fn bind_clocks(simulation: &mut Simulation, meshes: &mut MeshCache) {
    let world = simulation.world();
    let mut models = BTreeSet::new();
    world.for_each2::<AnimationState, Animator>(|key, state, _| {
        if !state.machine.is_empty() {
            if let Some(model) = world.primary_model(key) {
                models.insert(model);
            }
        }
    });
    let mut durations = BTreeMap::new();
    for model in models {
        let Ok(Some(mesh)) = meshes.get(model) else {
            continue;
        };
        let Some(set) = &mesh.animations else {
            continue;
        };
        let mut clips = BTreeMap::new();
        for clip in &set.clips {
            if !clip.name.is_empty() && clip.duration.is_finite() && clip.duration > 0. {
                clips.entry(clip.name.clone()).or_insert(clip.duration);
            }
        }
        durations.insert(model.to_owned(), clips);
    }
    simulation.set_model_clip_durations(durations);
}

/// 只按声明的工程内路径或 GUID 读取，已打包时由 AssetPaths 查包内索引。
pub fn read_transform_clip(
    assets: &xgc_asset::AssetPaths,
    reference: &str,
) -> Result<xgc_sim::AnimationClip, String> {
    let problem = |hint: &str| format!("Transform clip {reference}   {hint}");
    let path = assets
        .resolve_direct(reference)
        .map_err(|_| problem("File not found"))?;
    if !path
        .to_string_lossy()
        .to_ascii_lowercase()
        .ends_with(".anim.ron")
    {
        return Err(problem("Expected an .anim.ron file"));
    }
    let bytes = assets
        .read_file(&path)
        .map_err(|_| problem("Cannot read file"))?;
    let source = std::str::from_utf8(&bytes).map_err(|_| problem("Expected UTF-8 text"))?;
    let clip = xgc_sim::load_clip_ron(source).map_err(|_| problem("Invalid RON or key data"))?;
    clip.validate_transform().map_err(|err| problem(&err))?;
    Ok(clip)
}

/// 启动与切场共用预检。资源缺失时不能让半个新世界替代正在运行的关卡。
pub(super) fn transforms(
    assets: &xgc_asset::AssetPaths,
    entities: &[xgc_world::EntityData],
) -> Result<xgc_sim::AnimationLibrary, String> {
    use xgc_world::{Component, Transform};
    let mut library = xgc_sim::AnimationLibrary::new();
    for e in entities {
        let Some(data) = e.components.iter().find(|c| c.component == Animator::ID) else {
            continue;
        };
        let string = |name: &str| {
            data.fields
                .iter()
                .find(|(field, _)| field == name)
                .and_then(|(_, v)| v.as_string())
                .unwrap_or_default()
        };
        let file = string("transform_clip");
        if file.is_empty() {
            continue;
        }
        if !e.components.iter().any(|c| c.component == Transform::ID)
            || !string("clip").is_empty()
            || !string("root_motion").is_empty()
            || e.components
                .iter()
                .any(|c| c.component == AnimationState::ID)
        {
            return Err(format!("Object {} needs a local Transform and a separate Animator without a model clip, root motion or state machine", e.id));
        }
        if library.file(file).is_none() {
            library.bind_file(file.to_owned(), read_transform_clip(assets, file)?);
        }
    }
    Ok(library)
}

pub(super) fn bind_transforms(
    assets: &xgc_asset::AssetPaths,
    simulation: &mut Simulation,
) -> Result<(), String> {
    let world = simulation.world();
    let mut sources = Vec::new();
    world.for_each::<Animator>(|key, a| {
        if !a.transform_clip.is_empty() {
            if let Some(entity) = world.entity(key).and_then(|id| world.entity_data(id)) {
                sources.push(entity);
            }
        }
    });
    simulation.set_transform_clips(transforms(assets, &sources)?);
    Ok(())
}
