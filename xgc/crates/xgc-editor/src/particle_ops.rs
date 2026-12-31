//! 只在副本里模拟选中的发射器。检查器和视口共用同一帧结果，计时和追帧不依赖窗口。
use crate::{authoring::SceneToken, EditorState};
use std::time::Duration;
use xgc_base::EntityId;
use xgc_host::FixedStepClock;
use xgc_sim::{ParticleSystem, FIXED_DT};
use xgc_world::{GlobalTransform, ParticleEmitter, ParticleQuad, World};

mod drafts;
pub(crate) use drafts::Drafts;
#[cfg(test)]
mod tests;

pub(crate) const INITIAL_END: u32 = 600;

pub(crate) struct Preview {
    scene: SceneToken,
    entity: EntityId,
    world: World,
    system: ParticleSystem,
    frame: u32,
    target: u32,
    timeline_end: u32,
    running: bool,
    clock: FixedStepClock,
    last: Option<f64>,
    last_frame_id: Option<u64>,
}

pub(crate) fn selected(
    state: &EditorState,
) -> Option<(EntityId, &ParticleEmitter, GlobalTransform)> {
    if state.is_playing() {
        return None;
    }
    let id = state.selected()?;
    let world = state.world();
    let key = world.key(id)?;
    Some((id, world.get(key)?, *world.get(key)?))
}

impl Preview {
    pub(crate) fn is_selected(&self, state: &EditorState) -> bool {
        self.scene.check(state).is_ok()
            && !state.is_playing()
            && state.selected() == Some(self.entity)
    }

    pub(crate) fn new(
        state: &EditorState,
        entity: EntityId,
        emitter: &ParticleEmitter,
        pose: GlobalTransform,
    ) -> Self {
        let mut world = World::new();
        // 独立世界不复用主世界的句柄，但发射器身份要和作者看到的一致。
        world.reserve_entity_ids(entity.raw());
        world.spawn((emitter.clone(), pose));
        Self {
            scene: state.scene_context.clone(),
            entity,
            world,
            system: ParticleSystem::new(),
            frame: 0,
            target: 0,
            timeline_end: INITIAL_END,
            running: false,
            clock: FixedStepClock::new(FIXED_DT),
            last: None,
            last_frame_id: None,
        }
    }

    fn matches(&self, emitter: &ParticleEmitter, pose: GlobalTransform) -> bool {
        let Some((_, key)) = self.world.entity_keys().next() else {
            return false;
        };
        self.world.get(key) == Some(emitter) && self.world.get(key) == Some(&pose)
    }

    pub(crate) fn seek(&mut self, frame: u32, running: bool) {
        if frame < self.frame {
            self.system.clear();
            self.frame = 0;
        }
        self.target = frame;
        self.running = running;
        self.clock.reset();
        self.last = None;
    }

    pub(crate) fn frame(&self) -> u32 {
        self.frame
    }
    pub(crate) fn target(&self) -> u32 {
        self.target
    }
    pub(crate) fn timeline_end(&self) -> u32 {
        self.timeline_end
    }
    pub(crate) fn running(&self) -> bool {
        self.running
    }

    /// 重开同一工程也会产生新场景。仅在原场景里允许参数变更后重算预览。
    pub(crate) fn sync(view: &mut Option<Self>, state: &EditorState) -> bool {
        let Some(current) = view.as_mut() else {
            return false;
        };
        let Some((id, emitter, pose)) = selected(state).filter(|_| current.is_selected(state))
        else {
            *view = None;
            return false;
        };
        if current.matches(emitter, pose) {
            return false;
        }
        let mut next = Self::new(state, id, emitter, pose);
        next.timeline_end = current.timeline_end;
        next.seek(current.target, current.running);
        *current = next;
        true
    }

    /// 返回下次需要刷新的等待时间。重复布局不能多追一批，倒退的时间戳不能多算一段。
    pub(crate) fn advance(&mut self, frame_id: u64, now: f64, blocked: bool) -> Option<Duration> {
        if blocked || !now.is_finite() {
            self.last = None;
            return None;
        }
        if self.last_frame_id.is_some_and(|last| frame_id <= last) {
            return None;
        }
        self.last_frame_id = Some(frame_id);
        let mut wake = None;
        if self.running && self.target == self.frame {
            let then = self.last.unwrap_or(now);
            self.last = Some(now.max(then));
            let dt = (now - then).clamp(0., 1.);
            let (steps, wait) = self.clock.advance(Duration::from_secs_f64(dt));
            self.target = self.target.saturating_add(steps);
            wake = Some(wait);
        }
        // 拖动进度或修改参数后分批追到指定帧。重算期间不用墙钟时间额外推进。
        for _ in self.frame..self.frame.saturating_add(12).min(self.target) {
            self.system.update(FIXED_DT, &self.world);
            self.frame += 1;
        }
        self.timeline_end = self.timeline_end.max(self.target);
        if self.frame < self.target || (self.running && self.last.is_none()) {
            wake = Some(Duration::ZERO);
        }
        wake
    }

    pub(crate) fn quads(&self) -> &[ParticleQuad] {
        self.system.quads()
    }

    pub(crate) fn bounds(&self, pose: GlobalTransform) -> ([f32; 3], [f32; 3]) {
        let mut min = pose.position;
        let mut max = pose.position;
        for quad in self.quads() {
            for i in 0..3 {
                min[i] = min[i].min(quad.position[i] - quad.size);
                max[i] = max[i].max(quad.position[i] + quad.size);
            }
        }
        (min, max)
    }
}
