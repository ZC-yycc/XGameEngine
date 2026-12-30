//! 每个视口样本可对应零步、一步或多次追帧。系统和宿主各自累加到同一帧边界。
use super::ScriptedRunner;
use std::time::Duration;
use xgc_sim::SystemTimes;

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixedProfile {
    pub count: u32,
    pub generation: u64,
    pub total: Duration,
    pub scripts: Option<Duration>,
    pub native: Option<Duration>,
    pub particles: Option<Duration>,
    pub audio: Option<Duration>,
    pub requests: Option<Duration>,
    pub systems: SystemTimes,
    pub slowest: Option<xgc_script::HookCost>,
}
impl ScriptedRunner {
    pub fn profile_steps(&mut self, active: bool) {
        if active == self.profile.is_some() {
            return;
        }
        self.profile = active.then(Default::default);
        self.runtime.profile_hooks(active);
        self.simulation.profile_systems(active);
    }
    pub fn take_profile(&mut self) -> Option<FixedProfile> {
        let mut p = std::mem::take(self.profile.as_deref_mut()?);
        p.systems = self.simulation.take_system_times().unwrap_or_default();
        p.slowest = self.runtime.take_slowest_hook();
        Some(p)
    }
}

pub(super) fn measure<R>(slot: Option<&mut Option<Duration>>, run: impl FnOnce() -> R) -> R {
    let Some(slot) = slot else { return run() };
    let start = std::time::Instant::now();
    let value = run();
    *slot.get_or_insert_default() += start.elapsed();
    value
}
