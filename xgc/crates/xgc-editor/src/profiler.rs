//! 一帧只有一份提交与驻留统计，场景和游戏相机各自可以缺测。
use crate::{authoring::SceneToken, EditorState};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use xgc_render::{RenderStats, Renderer};

pub mod display;
#[cfg(test)]
mod tests;

const LIMIT: usize = 180;

/// 世界修订号和关卡代数在重开时都可能重复。只有同轮试玩才共享采样。
pub(crate) struct Source {
    scene: SceneToken,
    play: Option<(Arc<()>, u64)>,
}

impl Source {
    pub(crate) fn capture(state: &EditorState) -> Self {
        Self {
            scene: state.scene_context.clone(),
            play: state
                .play_scene_generation()
                .map(|generation| (state.edit_context.clone(), generation)),
        }
    }
    pub(crate) fn current(&self, state: &EditorState) -> bool {
        self.scene.check(state).is_ok()
            && match (&self.play, state.play_scene_generation()) {
                (None, None) => true,
                (Some((edit, old)), Some(now)) => {
                    *old == now && Arc::ptr_eq(edit, &state.edit_context)
                }
                _ => false,
            }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Camera {
    pub stats: RenderStats,
    pub size: [u32; 2],
}

#[derive(Default)]
pub(crate) struct Residency {
    pub models: usize,
    pub bytes: usize,
    pub budget: usize,
    pub meshes: usize,
    pub skins: usize,
}

impl From<&Renderer> for Residency {
    fn from(renderer: &Renderer) -> Self {
        let cache = renderer.meshes();
        Self {
            models: cache.len(),
            bytes: cache.bytes(),
            budget: cache.budget_bytes(),
            meshes: renderer.gpu_mesh_count(),
            skins: renderer.gpu_skin_mesh_count(),
        }
    }
}

pub(crate) struct Frame {
    pub id: u64,
    pub step: Option<u64>,
    pub paused: bool,
    pub scene: Option<Camera>,
    pub game: Option<Camera>,
    pub interval: Option<Duration>,
    pub submission: Duration,
    pub cache: Residency,
}

/// 只在实际提交成功后消费。跨步、暂停、切场或已被后续提交取代的请求不得入列。
pub(crate) struct Capture {
    id: u64,
    start: Instant,
    step: Option<u64>,
    paused: bool,
}

#[derive(Default)]
pub(crate) struct Stats {
    sequence: u64,
    pending: Option<u64>,
    frames: VecDeque<Frame>,
    selected: Option<usize>,
    stopped: bool,
    pub scene: bool,
    previous: Option<Instant>,
    reason: Option<&'static str>,
    source: Option<Source>,
}

impl Stats {
    pub(crate) fn sync(&mut self, state: &EditorState) {
        if !self
            .source
            .as_ref()
            .is_some_and(|source| source.current(state))
        {
            self.clear();
            self.stopped = false;
            self.source = Some(Source::capture(state));
        }
    }

    pub(crate) fn clear(&mut self) {
        self.frames.clear();
        self.selected = None;
        self.pending = None;
        self.stopped = true;
        self.previous = None;
        self.reason = None;
    }

    pub(crate) fn frames(&self) -> &VecDeque<Frame> {
        &self.frames
    }
    pub(crate) fn stopped(&self) -> bool {
        self.stopped
    }
    pub(crate) fn reason(&self) -> Option<&'static str> {
        self.reason
    }
    pub(crate) fn current(&self) -> Option<&Frame> {
        match self.selected {
            Some(i) => self.frames.get(i),
            None => self.frames.back(),
        }
    }

    pub(crate) fn index(&self) -> Option<usize> {
        self.selected.or_else(|| self.frames.len().checked_sub(1))
    }

    #[cfg(test)]
    pub(crate) fn snapshot(&self) -> Option<(u64, Option<Camera>, Option<Camera>)> {
        self.current().map(|f| (f.id, f.game, f.scene))
    }

    pub(crate) fn begin(
        &mut self,
        state: &EditorState,
        visible: bool,
        canvas: bool,
    ) -> Option<Capture> {
        self.sync(state);
        self.sequence += 1;
        self.pending = None;
        if !visible || self.stopped {
            self.previous = None;
            return None;
        }
        if canvas {
            self.unavailable("HUD layout preview is separate from Scene and Game.");
            return None;
        }
        let paused = state.is_paused();
        let step = state.is_playing().then_some(state.play_log.step);
        if paused
            && self.reason.is_none()
            && self
                .frames
                .back()
                .is_some_and(|f| f.paused && f.step == step)
        {
            self.previous = None;
            return None;
        }
        self.pending = Some(self.sequence);
        Some(Capture {
            id: self.sequence,
            start: Instant::now(),
            step,
            paused,
        })
    }

    pub(crate) fn unavailable(&mut self, reason: &'static str) {
        self.previous = None;
        self.pending = None;
        self.reason = Some(reason);
    }

    pub(crate) fn finish(
        &mut self,
        state: &EditorState,
        renderer: &Renderer,
        capture: Capture,
        game: Option<Camera>,
        scene: Option<Camera>,
    ) {
        let submission = capture.start.elapsed();
        self.record(state, capture, submission, renderer.into(), game, scene);
    }

    fn record(
        &mut self,
        state: &EditorState,
        capture: Capture,
        submission: Duration,
        cache: Residency,
        game: Option<Camera>,
        scene: Option<Camera>,
    ) {
        if self.pending != Some(capture.id) {
            return;
        }
        self.pending = None;
        if !self
            .source
            .as_ref()
            .is_some_and(|source| source.current(state))
        {
            self.sync(state);
            return;
        }
        if capture.step != state.is_playing().then_some(state.play_log.step)
            || capture.paused != state.is_paused()
        {
            self.previous = None;
            return;
        }
        if (game.is_none() && scene.is_none())
            || [scene, game].iter().flatten().any(|c| c.size.contains(&0))
        {
            self.unavailable("No rendered camera. Check the viewport and retry.");
            return;
        }
        let interval = if capture.paused {
            self.previous = None;
            None
        } else {
            self.previous
                .replace(capture.start)
                .and_then(|t| capture.start.checked_duration_since(t))
                .filter(|v| !v.is_zero())
        };
        self.reason = None;
        if self.frames.len() == LIMIT {
            self.frames.pop_front();
        }
        self.frames.push_back(Frame {
            id: capture.id,
            step: capture.step,
            paused: capture.paused,
            scene,
            game,
            interval,
            submission,
            cache,
        });
    }

    pub(crate) fn hold(&mut self) {
        self.selected = self.frames.len().checked_sub(1);
        self.pending = None;
        self.stopped = true;
        self.previous = None;
    }

    pub(crate) fn live(&mut self) {
        self.selected = None;
        self.stopped = false;
        self.previous = None;
        self.reason = None;
    }

    /// 列表滚动后相同下标可能已是另一帧。命令使用实际帧号。
    pub(crate) fn select(&mut self, id: u64) -> bool {
        let Some(index) = self.frames.iter().position(|f| f.id == id) else {
            return false;
        };
        self.hold();
        self.selected = Some(index);
        true
    }
}
