//! 只在宿主请求时计时，系统耗时沿实际派发顺序累加，不影响计划或世界快照。
use crate::{Simulation, System};
use std::time::{Duration, Instant};
use xgc_world::World;

#[derive(Default, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemTimes {
    pub physics: Option<Duration>,
    pub animation: Option<Duration>,
    pub interface: Option<Duration>,
    pub movement: Option<Duration>,
    pub hierarchy: Option<Duration>,
    pub audio: Option<Duration>,
    pub prepare: Option<Duration>,
    pub parallel: Option<Duration>,
    pub other: Option<Duration>,
}

pub(crate) fn dispatch(
    times: &mut Option<Box<SystemTimes>>,
    system: &mut dyn System,
    world: &mut World,
    dt: f32,
) {
    let Some(t) = times else {
        return system.run(world, dt);
    };
    let start = Instant::now();
    system.run(world, dt);
    let elapsed = start.elapsed();
    let slot = match system.name() {
        "rapier" => &mut t.physics,
        "animation" | "animation_layers" | "animation_state" | "animation_apply"
        | "skeleton_pose" => &mut t.animation,
        "ui_layout" | "ui_interaction" | "ui_focus" => &mut t.interface,
        "velocity" | "character_jump" => &mut t.movement,
        "hierarchy" => &mut t.hierarchy,
        "audio_mixer" => &mut t.audio,
        _ => &mut t.other,
    };
    *slot.get_or_insert_default() += elapsed;
}
impl Simulation {
    pub fn profile_systems(&mut self, on: bool) {
        if on {
            self.schedule.times.get_or_insert_with(Default::default);
        } else {
            self.schedule.times = None;
        }
    }
    pub fn take_system_times(&mut self) -> Option<SystemTimes> {
        self.schedule.times.as_deref_mut().map(std::mem::take)
    }
}
