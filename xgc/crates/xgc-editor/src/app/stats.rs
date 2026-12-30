//! 与画面同一次渲染返回的计数。共享的提交耗时和模型缓存不能拆到两台相机上。
use super::{theme::*, windows::Tab, EditorApp, EditorState};
use eframe::egui::{self, Ui};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use xgc_render::{RenderStats, Renderer};

pub(super) mod device;
mod display;
mod steps;
use crate::resource_ops::Binding;
use xgc_base::EntityId;

const LIMIT: usize = 180;

#[derive(Clone, Copy)]
pub(super) struct Camera {
    pub stats: RenderStats,
    pub size: [u32; 2],
}

struct Frame {
    gpu: Option<Result<device::Gpu, &'static str>>,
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
    sequence: u64,
    frames: VecDeque<Frame>,
    selected: Option<usize>,
    stopped: bool,
    scene: bool,
    previous: Option<Instant>,
    reason: Option<&'static str>,
    generation: Option<u64>,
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
        self.frames.clear();
        self.selected = None;
        self.previous = None;
        self.reason = None;
    }

    fn current(&self) -> Option<&Frame> {
        match self.selected {
            Some(index) => self.frames.get(index),
            None => self.frames.back(),
        }
    }

    #[cfg(test)]
    pub(super) fn snapshot(&self) -> Option<(u64, Option<Camera>, Option<Camera>)> {
        self.current().map(|f| (f.id, f.game, f.scene))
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
        if self.frames.len() == LIMIT {
            self.frames.pop_front();
        }
        let cache = renderer.meshes();
        self.frames.push_back(Frame {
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
        self.selected = self.frames.len().checked_sub(1);
        self.stopped = true;
        self.previous = None;
    }

    fn live(&mut self) {
        self.stopped = false;
        self.selected = None;
        self.previous = None;
        self.reason = None;
    }

    fn controls(&mut self, ui: &mut Ui, profile: bool) -> bool {
        let mut switch = false;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.scene, false, "Game camera");
            ui.selectable_value(&mut self.scene, true, "Scene camera");
            ui.separator();
            let toggle = match (profile, self.stopped) {
                (false, false) => "Freeze",
                (false, true) => "Live",
                (true, false) => "Pause Capture",
                (true, true) => "Record",
            };
            if ui
                .add_enabled(
                    self.stopped || (self.current().is_some() && self.reason.is_none()),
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
                self.device_button(ui);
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
                    self.current().is_some() && self.reason.is_none(),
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

    fn timeline(&mut self, ui: &mut Ui) {
        let end = self.frames.len() - 1;
        let mut chosen = false;
        let mut pos = self.selected.unwrap_or(end);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Selected frame");
            if ui
                .add_enabled(pos > 0, egui::Button::new("Previous"))
                .clicked()
            {
                pos -= 1;
            }
            if ui
                .add_enabled(pos < end, egui::Button::new("Next"))
                .clicked()
            {
                pos += 1;
            }
            ui.colored_label(MUTED, format!("{} of {}", pos + 1, end + 1));
            ui.separator();
            let peak = self.peak_steps();
            if ui
                .add_enabled(peak.is_some(), egui::Button::new("Peak Steps"))
                .on_hover_text("Select the frame with the highest total fixed step time.")
                .clicked()
            {
                pos = peak.unwrap();
                chosen = true;
            }
            if ui
                .button("Peak Submit")
                .on_hover_text("Select the frame with the longest CPU submission.")
                .clicked()
            {
                pos = self
                    .frames
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, f)| f.submission)
                    .unwrap()
                    .0;
                chosen = true;
            }
            if ui.available_rect_before_wrap().width() < 112. {
                ui.end_row();
            }
            ui.label("CPU submit (ms)");
        });
        // 每根柱对应一个真实样本，横向位置按捕获顺序。图中只比较同口径的 CPU 提交耗时。
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 44.),
            egui::Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2., BASE);
        let peak = self
            .frames
            .iter()
            .map(|f| f.submission)
            .max()
            .unwrap()
            .as_secs_f32();
        let stride = rect.width().max(1.) / self.frames.len() as f32;
        let index = |x: f32| (((x - rect.left()) / stride) as usize).min(end);
        if let Some(cursor) = response.interact_pointer_pos() {
            pos = index(cursor.x);
        }
        for (i, f) in self.frames.iter().enumerate() {
            let x = rect.left() + i as f32 * stride;
            let h = rect.height() * f.submission.as_secs_f32() / peak.max(f32::EPSILON);
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(x, rect.bottom() - h),
                    egui::pos2(x + (stride - 1.).max(1.), rect.bottom()),
                ),
                0.,
                if i == pos { GOLD } else { BLUE },
            );
        }
        let picked = response.clicked() || response.dragged();
        if let Some(cursor) = response.hover_pos() {
            let f = &self.frames[index(cursor.x)];
            response.on_hover_text(format!(
                "Frame {}   CPU submit {:.3} ms",
                f.id,
                ms(f.submission)
            ));
        }
        if pos != self.selected.unwrap_or(end) || picked || chosen {
            self.hold();
            self.selected = Some(pos);
        }
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        profile: bool,
        state: &EditorState,
        locate: &mut Option<(EntityId, Binding)>,
    ) -> bool {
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
        if self.frames.is_empty() {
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
        egui::ScrollArea::vertical()
            .id_salt("render-inspection")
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
                    if self.stopped {
                        ui.colored_label(GOLD, "Frozen");
                    }
                });
                if profile {
                    if frame.gpu.is_some() {
                        frame.device_details(ui, self.device.supported);
                    }
                    *locate = frame.steps(ui, state);
                    if frame.gpu.is_none() {
                        frame.device_details(ui, self.device.supported);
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
        switch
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
        self.stats.scene = false;
        self.open_tab(Tab::Stats);
    }
}
