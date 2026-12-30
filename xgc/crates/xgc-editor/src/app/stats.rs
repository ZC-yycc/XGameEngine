//! 与画面同一次渲染返回的计数。共享的提交耗时和模型缓存不能拆到两台相机上。
use super::{theme::*, windows::Tab, EditorApp, EditorState};
use eframe::egui::{self, Ui};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use xgc_render::{RenderStats, Renderer};

mod archive;
pub(super) mod device;
mod display;
mod steps;
mod timeline;
use crate::resource_ops::Binding;
use xgc_base::EntityId;

const LIMIT: usize = 180;

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Camera {
    pub stats: RenderStats,
    pub size: [u32; 2],
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    gpu: Option<Result<device::Gpu, device::Failure>>,
    assets: Option<Box<xgc_render::ModelTimings>>,
    fixed: Option<Box<xgc_host::FixedProfile>>,
    id: u64,
    step: Option<u64>,
    paused: bool,
    scene: Option<Camera>,
    game: Option<Camera>,
    interval: Option<Duration>,
    submission: Duration,
    models: usize,
    bytes: usize,
    budget: usize,
    meshes: usize,
    skins: usize,
}

#[derive(Default)]
pub(super) struct Stats {
    device: device::Device,
    display: display::Trace,
    archive: archive::Library,
    source: Option<archive::Source>,
    data: History,
    sequence: u64,
    stopped: bool,
    previous: Option<Instant>,
    reason: Option<&'static str>,
    generation: Option<u64>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    chart: timeline::Chart,
    frames: VecDeque<Frame>,
    selected: Option<usize>,
    scene: bool,
}

impl Stats {
    pub(super) fn sync(&mut self, state: &EditorState) {
        let generation = state.play_scene_generation();
        if self.generation != generation {
            self.clear();
            self.stopped = false;
            self.generation = generation;
        }
    }

    fn clear(&mut self) {
        self.device.request = false;
        self.data.chart.reset();
        self.source = None;
        self.data.frames.clear();
        self.data.selected = None;
        self.previous = None;
        self.reason = None;
    }

    #[cfg(test)]
    pub(super) fn snapshot(&self) -> Option<(u64, Option<Camera>, Option<Camera>)> {
        self.data.current().map(|f| (f.id, f.game, f.scene))
    }

    pub(super) fn begin(&mut self, state: &EditorState, visible: bool, canvas: bool) -> bool {
        self.sync(state);
        self.sequence += 1;
        if !visible || self.stopped {
            self.device.request = false;
            self.previous = None;
            return false;
        }
        if canvas {
            self.unavailable("HUD layout preview is separate from Scene and Game.");
            return false;
        }
        if !self.device.request
            && state.is_paused()
            && self.reason.is_none()
            && self
                .data
                .frames
                .back()
                .is_some_and(|f| f.paused && f.step == Some(state.play_log.step))
        {
            self.previous = None;
            return false;
        }
        true
    }

    pub(super) fn unavailable(&mut self, reason: &'static str) {
        self.previous = None;
        self.reason = Some(reason);
    }

    pub(super) fn finish(
        &mut self,
        state: &mut EditorState,
        renderer: &Renderer,
        sample: device::Sample,
        game: Option<Camera>,
        scene: Option<Camera>,
    ) {
        let start = sample.start;
        let submission = sample.submission;
        let freeze = sample.gpu.is_some();
        let paused = state.is_paused();
        let interval = if paused {
            self.previous = None;
            None
        } else {
            self.previous
                .replace(start)
                .and_then(|prev| start.checked_duration_since(prev))
                .filter(|d| !d.is_zero())
        };
        self.reason = None;
        if self.data.frames.len() == LIMIT {
            self.data.frames.pop_front();
        }
        self.source
            .get_or_insert_with(|| archive::Source::record(state));
        let cache = renderer.meshes();
        self.data.frames.push_back(Frame {
            id: self.sequence,
            gpu: sample.gpu,
            assets: sample.models,
            fixed: state
                .play
                .as_mut()
                .and_then(|s| s.runner.take_profile())
                .filter(|p| p.count > 0)
                .map(Box::new),
            step: state.is_playing().then_some(state.play_log.step),
            paused,
            game,
            scene,
            interval,
            submission,
            models: cache.len(),
            bytes: cache.bytes(),
            budget: cache.budget_bytes(),
            meshes: renderer.gpu_mesh_count(),
            skins: renderer.gpu_skin_mesh_count(),
        });
        if freeze {
            self.hold();
        }
    }

    fn hold(&mut self) {
        self.data.selected = self.data.frames.len().checked_sub(1);
        self.stopped = true;
        self.previous = None;
    }

    fn live(&mut self) {
        self.data.chart.reset();
        self.stopped = false;
        self.data.selected = None;
        self.previous = None;
        self.reason = None;
    }

    fn controls(&mut self, ui: &mut Ui, profile: bool) -> bool {
        let mut switch = false;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.data.scene, false, "Game camera");
            ui.selectable_value(&mut self.data.scene, true, "Scene camera");
            ui.separator();
            let toggle = match (profile, self.stopped) {
                (false, false) => "Freeze",
                (false, true) => "Live",
                (true, false) => "Pause Capture",
                (true, true) => "Record",
            };
            if ui
                .add_enabled(
                    self.stopped || (self.data.current().is_some() && self.reason.is_none()),
                    egui::Button::new(toggle),
                )
                .clicked()
            {
                if self.stopped {
                    self.live();
                } else {
                    self.hold();
                }
            }
            if profile {
                self.data.chart.modules(ui);
                self.device_button(ui);
                if ui
                    .button("Captures")
                    .on_hover_text("Pause to save a capture or review a file.")
                    .clicked()
                {
                    if !self.stopped {
                        self.hold();
                    }
                    self.archive.browse();
                }
                if ui
                    .button("Display Trace")
                    .on_hover_text("Inspect a separate S6 window capture. Live capture will pause.")
                    .clicked()
                {
                    self.display.open = true;
                    if !self.stopped {
                        self.hold();
                    }
                }
                if ui.button("Clear").clicked() {
                    self.clear();
                    self.stopped = true;
                }
                switch = ui.button("Back to Stats").clicked();
            } else if ui
                .add_enabled(
                    self.data.current().is_some() && self.reason.is_none(),
                    egui::Button::new("Inspect Frame"),
                )
                .clicked()
            {
                if !self.stopped {
                    self.hold();
                }
                switch = true;
            }
        });
        switch
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        profile: bool,
        state: &EditorState,
        locate: &mut Option<(EntityId, Binding)>,
    ) -> bool {
        if profile && self.archive.active() {
            if !self.stopped {
                self.hold();
            }
            self.archive
                .show(ui, state, &self.data, self.source.as_ref(), &self.device);
            return false;
        }
        if !profile {
            self.archive.leave();
        }
        if profile && self.display.open {
            if !self.stopped {
                self.hold();
            }
            self.display.show(ui);
            return false;
        }
        let switch = self.controls(ui, profile);
        ui.separator();
        if let Some(reason) = self.reason {
            ui.colored_label(GOLD, reason);
            return switch;
        }
        if self.data.frames.is_empty() {
            ui.colored_label(
                MUTED,
                if self.stopped {
                    "No frames. Start recording to capture the viewport."
                } else {
                    "Waiting for a rendered view"
                },
            );
            return switch;
        }
        *locate = self
            .data
            .inspect(ui, profile, Some(state), self.device.supported);
        if self.data.selected.is_some() {
            self.stopped = true;
            self.previous = None;
        }
        switch
    }

    #[cfg(test)]
    pub(in crate::app) fn visible_ids(&self) -> Vec<u64> {
        self.data.visible_ids()
    }
}

impl History {
    fn current(&self) -> Option<&Frame> {
        match self.selected {
            Some(index) => self.frames.get(index),
            None => self.frames.back(),
        }
    }

    fn inspect(
        &mut self,
        ui: &mut Ui,
        profile: bool,
        state: Option<&EditorState>,
        supported: bool,
    ) -> Option<(EntityId, Binding)> {
        let mut locate = None;
        egui::ScrollArea::vertical()
            .id_salt(("render-inspection", state.is_none()))
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 10.).max(1.));
                if profile {
                    self.timeline(ui);
                }
                let frame = self.current().unwrap();
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Frame {}", frame.id));
                    if let Some(step) = frame.step {
                        if frame.paused {
                            ui.colored_label(GOLD, format!("Paused at step {step}"));
                        } else {
                            ui.label(format!("Play step {step}"));
                        }
                    } else {
                        ui.label("Edit mode");
                    }
                    if self.selected.is_some() && state.is_some() {
                        ui.colored_label(GOLD, "Frozen");
                    }
                });
                if profile {
                    if frame.gpu.is_some() {
                        frame.device_details(ui, supported);
                    }
                    locate = frame.steps(ui, state);
                    if frame.gpu.is_none() {
                        frame.device_details(ui, supported);
                    }
                }
                let camera = if self.scene { frame.scene } else { frame.game };
                if camera.is_none() {
                    ui.colored_label(
                        GOLD,
                        if self.scene {
                            "Scene was not rendered in this frame."
                        } else {
                            "Game was not rendered in this frame."
                        },
                    );
                }
                let draw = |ui: &mut Ui, n: usize| {
                    ui.push_id(n, |ui| match n {
                        0 => frame.timing(ui),
                        1 => {
                            if let Some(view) = camera {
                                view.show(ui, self.scene);
                            }
                        }
                        _ => frame.residency(ui),
                    });
                };
                if ui.available_width() >= 870. {
                    ui.columns(3, |cols| {
                        for (i, col) in cols.iter_mut().enumerate() {
                            draw(col, i);
                        }
                    });
                } else {
                    for i in 0..3 {
                        draw(ui, i);
                    }
                }
            });
        locate
    }
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.
}

fn metric(ui: &mut Ui, label: &str, value: impl ToString) {
    ui.horizontal(|ui| {
        ui.colored_label(MUTED, label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.monospace(value.to_string());
        });
    });
}

impl Frame {
    fn timing(&self, ui: &mut Ui) {
        ui.separator();
        ui.strong("Viewport timing");
        metric(ui, "CPU submit", format!("{:.3} ms", ms(self.submission)));
        if let Some(dt) = self.interval {
            metric(ui, "Frame interval", format!("{:.2} ms", ms(dt)));
            metric(
                ui,
                "Viewport rate",
                format!("{:.1} FPS", 1. / dt.as_secs_f64()),
            );
        } else {
            ui.colored_label(
                MUTED,
                if self.paused {
                    "Rate unavailable while paused."
                } else {
                    "Rate needs two consecutive frames."
                },
            );
        }
        ui.colored_label(
            MUTED,
            "CPU submission covers all rendered views and excludes timestamp readback.",
        );
    }

    fn residency(&self, ui: &mut Ui) {
        ui.separator();
        ui.strong("Shared model cache");
        metric(ui, "Resident models", self.models);
        metric(ui, "Estimated bytes", self.bytes);
        metric(ui, "Budget in bytes", self.budget);
        metric(ui, "GPU meshes", self.meshes);
        metric(ui, "GPU skin meshes", self.skins);
    }
}

impl Camera {
    fn show(self, ui: &mut Ui, scene: bool) {
        ui.separator();
        let [w, h] = self.size;
        ui.strong(format!(
            "{}   {w} × {h}",
            if scene { "Scene" } else { "Game" }
        ));
        let s = self.stats;
        metric(ui, "Draw calls", s.draw_calls);
        metric(ui, "Draws", s.draws);
        metric(ui, "Culled instances", s.culled_instances);
        metric(ui, "UI draws", s.ui_draws);
        metric(ui, "Logical stages", s.passes);
        metric(ui, "Sun shadow calls", s.directional_shadow_draw_calls);
        metric(ui, "Point shadow calls", s.point_shadow_draw_calls);
        metric(ui, "Shadow culls", s.culled_shadow_instances);
    }
}

impl EditorApp<'_> {
    pub(super) fn stats_panel(&mut self, ui: &mut Ui, profile: bool) {
        self.stats.device.supported = self.viewport.as_ref().is_some_and(|v| {
            v.context
                .device()
                .features()
                .contains(eframe::wgpu::Features::TIMESTAMP_QUERY)
        });
        self.stats.device.maximized = self.windows.maximized();
        let mut locate = None;
        if self.stats.show(ui, profile, &self.state, &mut locate) {
            self.open_tab(if profile { Tab::Stats } else { Tab::Profiler });
        }
        if let Some((id, slot)) = locate {
            if !self.stats.stopped {
                self.stats.hold();
            }
            self.reveal_resource(id, slot);
        }
    }
    pub(super) fn game_stats(&mut self) {
        self.stats.data.scene = false;
        self.open_tab(Tab::Stats);
    }
}
