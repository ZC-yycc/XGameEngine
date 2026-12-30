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
