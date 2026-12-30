//! 只为已启用诊断的会话保留最近一步。动作边沿在脚本步末清除，届时再采样会漏掉短按。
use super::{BTreeMap, ScriptRuntime, ScriptView};
use xgc_base::{EntityId, EntityKey};
use xgc_world::{FiredAnimEvent, Velocity, World};

#[derive(Clone, Default)]
pub struct ScriptObservation {
    watch: Option<EntityId>,
    pub velocity: Option<(EntityKey, [f32; 3])>,
    pub axes: BTreeMap<String, f32>,
    pub actions: BTreeMap<String, crate::view::ActionState>,
    pub handled: Vec<FiredAnimEvent>,
    pub paused: bool,
}

impl ScriptObservation {
    pub(super) fn begin(&mut self, view: &ScriptView, world: &World) {
        // 此处物理已经结算，脚本还没为下一步覆盖水平速度。
        self.velocity = self.watch.and_then(|id| {
            let key = world.key(id)?;
            Some((key, world.get::<Velocity>(key)?.linear))
        });
        self.axes.clone_from(&view.axes);
        self.actions.clone_from(&view.actions);
        self.handled.clear();
        self.paused = view.game_paused;
    }
}

impl ScriptRuntime {
    pub fn watch_velocity(&mut self, watch: Option<EntityId>) {
        if let Some(s) = &mut self.observation {
            s.watch = watch;
        }
    }

    pub fn observation(&self) -> Option<&ScriptObservation> {
        self.observation.as_deref()
    }
}
