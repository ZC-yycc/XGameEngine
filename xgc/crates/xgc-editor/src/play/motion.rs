//! 仅记录当前选中角色已完成的固定步。切换实体或场景时不把旧对象的历史带回来。
use std::collections::VecDeque;
use xgc_base::{EntityId, EntityKey};
use xgc_host::{ScriptObservation, ScriptedRunner};
use xgc_world::{
    AnimationLayers, AnimationState, Animator, CharacterController, Transform, Velocity,
};

#[derive(Default)]
pub(crate) struct Trace {
    target: Option<(EntityId, EntityKey)>,
    frames: VecDeque<Sample>,
}

pub(crate) struct Sample {
    pub step: u64,
    pub controller: CharacterController,
    pub position: [f32; 3],
    pub velocity: Option<[f32; 3]>,
    pub next_velocity: Option<[f32; 3]>,
    pub input: ScriptObservation,
    pub emitted: Vec<String>,
    pub clip: String,
    pub time: f32,
    pub fade: Option<(String, f32)>,
    pub state: Option<String>,
    pub layers: Vec<(String, String, f32)>,
    pub parameters: Vec<(String, f32)>,
}

impl Trace {
    pub fn frames(&self, id: EntityId, key: EntityKey) -> Option<&VecDeque<Sample>> {
        (self.target == Some((id, key)) && !self.frames.is_empty()).then_some(&self.frames)
    }

    pub(super) fn capture(
        &mut self,
        runner: &ScriptedRunner,
        selected: Option<EntityId>,
        step: u64,
    ) {
        let world = runner.world();
        let target = selected
            .and_then(|id| Some((id, world.key(id)?)))
            .filter(|(_, key)| xgc_sim::owned_by_kcc(world, *key));
        if self.target != target {
            self.frames.clear();
            self.target = target;
        }
        let Some((id, key)) = target else { return };
        let (Some(controller), Some(animator), Some(transform), Some(input)) = (
            world.get::<CharacterController>(key),
            world.get::<Animator>(key),
            world.get::<Transform>(key),
            runner.script_observation(),
        ) else {
            self.frames.clear();
            return;
        };
        let s = world.get::<AnimationState>(key);
        let layers = world
            .get::<AnimationLayers>(key)
            .map(|stack| {
                stack
                    .layers
                    .iter()
                    .map(|l| {
                        (
                            l.name.clone(),
                            l.effective_clip().to_owned(),
                            l.weight.clamp(0., 1.),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let fade = (animator.blend_duration > 0. && !animator.blend_from.is_empty()).then(|| {
            (
                animator.blend_from.clone(),
                (animator.blend_elapsed / animator.blend_duration).clamp(0., 1.),
            )
        });
        let mut input = input.clone();
        input.handled.retain(|e| e.entity == id);
        let emitted = world
            .animation_events()
            .iter()
            .filter(|e| !input.paused && e.entity == id)
            .map(|e| e.name.clone())
            .collect();
        if self.frames.len() == 300 {
            self.frames.pop_front();
        }
        self.frames.push_back(Sample {
            step,
            controller: controller.sanitized(),
            position: transform.position,
            velocity: input.velocity.filter(|(k, _)| *k == key).map(|(_, v)| v),
            next_velocity: world.get::<Velocity>(key).map(|v| v.linear),
            input,
            emitted,
            clip: animator.clip.clone(),
            time: animator.time,
            fade,
            state: s.filter(|s| !s.state.is_empty()).map(|s| s.state.clone()),
            layers,
            parameters: s
                .map(|s| s.parameters.iter().map(|(k, v)| (k.clone(), *v)).collect())
                .unwrap_or_default(),
        });
    }
}
