//! 只在作者明确请求时采一帧设备时间戳。先截断 CPU 区间，再查询设备并冻结结果。
use super::{ms, Stats, Ui, GOLD, MUTED};
use eframe::{egui, egui_wgpu::WgpuSetup, wgpu};
use std::time::{Duration, Instant};
use xgc_render::{GpuContext, GpuPassTiming, ModelTimings, Renderer};

pub(in crate::app) fn setup(config: &mut WgpuSetup) {
    if let WgpuSetup::CreateNew {
        device_descriptor, ..
    } = config
    {
        let original = device_descriptor.clone();
        *device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut desc = original(adapter);
            desc.required_features |= adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
            desc
        });
    }
}

#[derive(Default)]
pub(super) struct Device {
    pub request: bool,
    pub adapter: Option<String>,
    pub supported: bool,
    pub maximized: bool,
}

pub(in crate::app) struct Capture {
    start: Instant,
    gpu: Option<bool>,
    models: bool,
}

pub(in crate::app) struct Sample {
    pub(super) start: Instant,
    pub(super) submission: Duration,
    pub(super) models: Option<Box<ModelTimings>>,
    pub(super) gpu: Option<Result<Gpu, Failure>>,
}
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) enum Failure {
    Busy,
    Readback,
    Empty,
}

impl Failure {
    fn message(&self) -> &'static str {
        match self {
            Self::Busy => "Timestamp queries unavailable. Check the device or retry.",
            Self::Readback => "Timestamp readback failed. Retry with a simpler view.",
            Self::Empty => "No timed passes in this view.",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Gpu {
    pub span: Duration,
    pub wait: Duration,
    pub passes: Vec<GpuPassTiming>,
}

impl Stats {
    pub(in crate::app) fn device_capture(
        &mut self,
        ctx: &mut GpuContext,
        renderer: &mut Renderer,
        profile: bool,
    ) -> Capture {
        self.device.adapter.get_or_insert_with(|| {
            let info = ctx.adapter_info();
            format!("{} / {:?}", info.name, info.backend)
        });
        let gpu = (std::mem::take(&mut self.device.request) && profile)
            .then(|| ctx.begin_pass_timings(256).is_ok());
        let models = profile && !self.data.chart.omit_models;
        if models {
            renderer.begin_model_timings();
        }
        Capture {
            start: Instant::now(),
            gpu,
            models,
        }
    }
    pub(super) fn device_button(&mut self, ui: &mut Ui) {
        let enabled = self.device.supported && !self.device.maximized;
        let hint = if self.device.supported {
            "Restore the viewport first."
        } else {
            "This device has no timestamp queries."
        };
        if ui
            .add_enabled(enabled, egui::Button::new("Capture GPU"))
            .on_hover_text("Freeze one new frame. Reading timestamps may stall Play.")
            .on_disabled_hover_text(hint)
            .clicked()
        {
            self.live();
            self.device.request = true;
        }
    }
    #[cfg(test)]
    pub(in crate::app) fn profile_next(&mut self, enabled: bool) {
        self.live();
        self.device.request = enabled;
    }
    #[cfg(test)]
    pub(in crate::app) fn device_data(
        &self,
    ) -> Option<(&[GpuPassTiming], Duration, &ModelTimings)> {
        let frame = self.data.current()?;
        let gpu = frame.gpu.as_ref()?.as_ref().ok()?;
        Some((&gpu.passes, gpu.span, frame.assets.as_deref()?))
    }
}

impl Capture {
    pub(in crate::app) fn finish(self, ctx: &mut GpuContext, renderer: &mut Renderer) -> Sample {
        let submission = self.start.elapsed();
        let models = if self.models {
            renderer.finish_model_timings().map(Box::new)
        } else {
            None
        };
        let gpu = self.gpu.map(|started| {
            if !started {
                return Err(Failure::Busy);
            }
            let wait = Instant::now();
            let passes = ctx.finish_pass_timings().map_err(|_| Failure::Readback)?;
            let wait = wait.elapsed();
            let span = passes
                .iter()
                .map(|p| p.end)
                .max()
                .filter(|d| !d.is_zero())
                .ok_or(Failure::Empty)?;
            Ok(Gpu { passes, span, wait })
        });
        Sample {
            start: self.start,
            submission,
            models,
            gpu,
        }
    }
}

impl super::Frame {
    pub(super) fn device_details(&self, ui: &mut Ui, supported: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("GPU span").on_hover_text(
                "From the first timestamp to the last, including gaps. This is not GPU busy time.",
            );
            match &self.gpu {
                Some(Ok(g)) => {
                    ui.monospace(format!("{:.3} ms", ms(g.span)));
                    ui.label(format!("{} timed passes", g.passes.len()));
                    ui.colored_label(MUTED, format!("Readback wait  {:.3} ms", ms(g.wait)));
                }
                Some(Err(err)) => {
                    ui.colored_label(GOLD, err.message());
                }
                None => {
                    ui.colored_label(
                        MUTED,
                        if supported {
                            "No query for this frame."
                        } else {
                            "Device timestamps unavailable."
                        },
                    );
                }
            }
            if ui.available_rect_before_wrap().width() < 320. {
                ui.end_row();
            } else {
                ui.separator();
            }
            ui.strong("First pixel");
            ui.colored_label(MUTED, "No display timing from the window host.");
        });
        if let Some(Ok(g)) = &self.gpu {
            let slow = g.passes.iter().max_by_key(|p| p.end - p.start).unwrap();
            ui.collapsing(
                format!(
                    "Longest timed pass    {}    {:.3} ms",
                    slow.label,
                    ms(slow.end - slow.start)
                ),
                |ui| {
                    ui.label("GPU times are relative to the first timed pass. Passes can overlap.");
                    for pass in &g.passes {
                        ui.horizontal_wrapped(|ui| {
                            ui.monospace(format!("{:.3} – {:.3} ms", ms(pass.start), ms(pass.end)));
                            ui.label(pass.label.as_ref());
                        });
                    }
                },
            );
        }
        if let Some(t) = &self.assets {
            if t.read.count == 0 && t.decode.count == 0 && t.upload.count == 0 {
                ui.colored_label(
                    MUTED,
                    "No model reads, decoding or uploads in this submission.",
                );
                return;
            }
            ui.strong("Model work on CPU").on_hover_text("Includes model source preparation and GPU buffer writes. Parallel workers can overlap. Background prefetch is excluded.");
            for (name, row) in [
                ("Source read", &t.read),
                ("Decode", &t.decode),
                ("Mesh upload", &t.upload),
            ] {
                if row.count > 0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(name);
                        ui.monospace(format!("{}   {:.3} ms", row.count, ms(row.total)));
                        ui.colored_label(GOLD, format!("Peak   {:.3} ms", ms(row.peak)));
                        let path = [row, &t.read, &t.decode]
                            .iter()
                            .filter(|other| other.model == row.model)
                            .find_map(|other| other.source.as_deref());
                        let file = path
                            .and_then(|p| p.file_name()?.to_str())
                            .unwrap_or(&row.model);
                        ui.add(egui::Label::new(file).truncate())
                            .on_hover_text(path.map_or_else(
                                || row.model.clone(),
                                |p| format!("{}\n{}", p.display(), row.model),
                            ));
                    });
                }
            }
        }
    }
}
