//! 实窗样本来自独立进程。每个索引固定对应一次呈现，缺测位置不能用后一帧补齐。
use super::{Ui, BASE, BLUE, GOLD, MUTED};
use eframe::egui;
use serde::Deserialize;
use std::{io::Read, path::Path};

#[derive(Default)]
pub(super) struct Trace {
    pub open: bool,
    file: String,
    loaded: Option<(String, Report)>,
    index: usize,
    error: Option<&'static str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    format: String,
    run: String,
    pid: u32,
    binary: String,
    log: String,
    refresh: u64,
    frames: Vec<Present>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Present {
    present_id: usize,
    update: u64,
    tessellation: u64,
    painter: u64,
    submit: u64,
    present: u64,
    gpu: u64,
    composition: u64,
    present_to_queue_upper: u64,
    pixel: Option<[u64; 2]>,
    after_queue: Option<[u64; 2]>,
}

fn ms(ns: u64) -> f64 {
    ns as f64 / 1e6
}

impl Report {
    fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        let r: Self = serde_json::from_slice(bytes)
            .map_err(|_| "Invalid S6 report. Check the JSON export.")?;
        let identity = |s: &str| s.len() == 64 && s.bytes().all(|x| x.is_ascii_hexdigit());
        let valid = ["stages", "continuous", "immediate", "mailbox"]
            .iter()
            .any(|kind| (1..=5).any(|i| r.run == format!("{kind}-{i}.log")));
        if r.format != "xgc-s6-1"
            || !valid
            || r.pid == 0
            || !identity(&r.binary)
            || !identity(&r.log)
            || !(1..=1_000_000_000).contains(&r.refresh)
        {
            return Err("Missing or invalid capture identity.");
        }
        let expected = if r.run.starts_with("continuous-") {
            60
        } else {
            30
        };
        if r.frames.len() != expected {
            return Err("Incomplete capture. Check the source archive.");
        }
        for (index, f) in r.frames.iter().enumerate() {
            if f.present_id != index + 1
                || f.update == 0
                || f.gpu < f.composition
                || f.gpu == 0
                || f.painter == 0
                || f.submit
                    .checked_add(f.present)
                    .is_none_or(|t| t > f.painter)
            {
                return Err("Invalid timing or present ID. Export the capture again.");
            }
            match (f.pixel, f.after_queue) {
                (None, None) => {}
                (Some([a, b]), Some([c, d]))
                    if a > 0
                        && a <= b
                        && c <= d
                        && d <= b
                        && c <= a
                        && a - c <= f.present_to_queue_upper => {}
                _ => return Err("Invalid first pixel or queue timing bounds."),
            }
        }
        Ok(r)
    }
    fn read(path: &Path) -> Result<Self, &'static str> {
        const LIMIT: u64 = 256 * 1024;
        if !path.is_file() {
            return Err("Choose a local S6 report file.");
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|_| "Cannot read the selected report.")?;
        if bytes.len() > LIMIT as usize {
            return Err("Report exceeds 256 KiB.");
        }
        Self::parse(&bytes)
    }
    fn timeline(&self, ui: &mut Ui, index: &mut usize) {
        let frames = &self.frames;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*index > 0, egui::Button::new("Previous"))
                .clicked()
            {
                *index -= 1;
            }
            if ui
                .add_enabled(*index + 1 < frames.len(), egui::Button::new("Next"))
                .clicked()
            {
                *index += 1;
            }
            let upper = frames
                .iter()
                .enumerate()
                .filter_map(|(i, f)| Some((i, f.pixel?[1])))
                .max_by_key(|v| v.1);
            if ui
                .add_enabled(upper.is_some(), egui::Button::new("Max Upper Bound"))
                .on_hover_text("Largest reported upper bound from present to first pixel output")
                .clicked()
            {
                *index = upper.unwrap().0;
            }
            ui.label(format!(
                "{} of {} reported",
                frames.iter().filter(|f| f.pixel.is_some()).count(),
                frames.len()
            ));
            ui.colored_label(MUTED, "Gaps have no first pixel sample.");
        });
        let (r, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(1.), 43.),
            egui::Sense::click_and_drag(),
        );
        let stride = r.width() / frames.len() as f32;
        let at = |x: f32| (((x - r.left()) / stride) as usize).min(frames.len() - 1);
        if let Some(p) = crate::app::clicks::plot_position(&response) {
            *index = at(p.x);
        }
        let painter = ui.painter_at(r);
        painter.rect_filled(r, 2., BASE);
        let limit = self.refresh * 2;
        let peak = frames
            .iter()
            .filter_map(|f| f.pixel.map(|x| x[1]))
            .max()
            .unwrap_or(limit)
            .max(limit);
        let y = |t: u64| r.bottom() - r.height() * t as f32 / peak as f32;
        for (i, f) in frames.iter().enumerate() {
            let x = r.left() + i as f32 * stride;
            let slot =
                egui::Rect::from_min_size(egui::pos2(x, r.top()), egui::vec2(stride, r.height()));
            if let Some([low, high]) = f.pixel {
                let mut bar = slot.shrink2(egui::vec2(0.6, 0.));
                bar.min.y = y(high);
                painter.rect_filled(bar, 0., if low > limit { GOLD } else { BLUE });
            }
            if *index == i {
                painter.rect_stroke(
                    slot.shrink(0.6),
                    0.,
                    egui::Stroke::new(1.5, egui::Color32::WHITE),
                );
            }
        }
        painter.hline(r.x_range(), y(limit) + 0.5, egui::Stroke::new(1., GOLD));
        if let Some(p) = response.hover_pos() {
            let f = &frames[at(p.x)];
            let value = f.pixel.map_or("Not reported".into(), |[a, b]| {
                format!("{:.3} – {:.3} ms", ms(a), ms(b))
            });
            response.on_hover_text(format!("Present {}    {value}", f.present_id));
        }
    }
    fn details(&self, ui: &mut Ui, index: usize) {
        let f = &self.frames[index];
        ui.spacing_mut().item_spacing.x = 10.;
        let limit = self.refresh * 2;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Present {}", f.present_id));
            if let Some([low, high]) = f.pixel {
                ui.label("First pixel output");
                ui.monospace(format!("{:.3} – {:.3} ms", ms(low), ms(high)));
                let status = if low > limit {
                    "Over two refresh periods"
                } else if high <= limit {
                    "Within two refresh periods"
                } else {
                    "Uncertain at threshold"
                };
                ui.colored_label(if high > limit { GOLD } else { MUTED }, status);
            } else {
                ui.colored_label(GOLD, "First pixel not reported");
            }
            ui.label(format!("Threshold   {:.3} ms", ms(limit)));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("CPU update   {:.3} ms", ms(f.update)));
            ui.label(format!("GPU work   {:.3} ms", ms(f.gpu)))
                .on_hover_text("Viewport span plus window composition");
            ui.label(format!("Present call   {:.3} ms", ms(f.present)));
            ui.label(format!(
                "Queue complete   ≤ {:.3} ms",
                ms(f.present_to_queue_upper)
            ));
        });
        if let Some([a, b]) = f.after_queue {
            ui.label(format!(
                "Queue complete to first pixel   {:.3} – {:.3} ms",
                ms(a),
                ms(b)
            ));
        }
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [
                ("Tessellation", f.tessellation),
                ("Painter", f.painter),
                ("Submit", f.submit),
                ("GPU composition", f.composition),
            ] {
                ui.colored_label(MUTED, format!("{label}   {:.3} ms", ms(value)));
            }
        });
        ui.separator();
        ui.label(format!(
            "{}   Process {}   Refresh {:.3} ms",
            self.run,
            self.pid,
            ms(self.refresh)
        ));
        for (label, digest) in [("Binary", &self.binary), ("Log", &self.log)] {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.add(egui::Label::new(egui::RichText::new(digest).monospace()).truncate())
                    .on_hover_text(digest);
            });
        }
        ui.colored_label(MUTED,"Imported trace. Timing starts at present and ends at display output, before panel response.");
    }
}

impl Trace {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back to Frames").clicked() {
                self.open = false;
            }
            let width = (ui.available_width() - 115.).clamp(164., 520.);
            let path = ui.add(
                egui::TextEdit::singleline(&mut self.file)
                    .hint_text("Path to S6 report")
                    .desired_width(width),
            );
            if path.changed() {
                self.error = None;
            }
            if ui.button("Read Report").clicked() {
                match Report::read(Path::new(self.file.trim().trim_matches('"'))) {
                    Ok(r) => {
                        self.loaded = Some((self.file.clone(), r));
                        self.index = 0;
                        self.error = None;
                    }
                    Err(err) => self.error = Some(err),
                }
            }
        });
        if let Some(err) = self.error {
            ui.colored_label(GOLD, err);
            if self.loaded.is_some() {
                ui.label("Showing the previous report.");
            }
        }
        let Some((loaded, r)) = &self.loaded else {
            ui.label("Open a local JSON report exported from a calibrated S6 window capture.");
            return;
        };
        if self.error.is_none() && loaded != &self.file {
            ui.colored_label(GOLD, "Path changed. Showing the previous report.");
        }
        egui::ScrollArea::vertical()
            .id_salt("display-report")
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 10.).max(1.));
                r.timeline(ui, &mut self.index);
                r.details(ui, self.index);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::Report;
    use serde_json::json;

    #[test]
    fn profile_display_rejects_crossed_bounds_incomplete_or_renumbered_samples() {
        let frames=(1..=30).map(|id|json!({
            "present_id":id,"update":100,"tessellation":90,"painter":20,"present":10,"submit":5,
            "gpu":8,"composition":2,"present_to_queue_upper":6,"pixel":[31,34],"after_queue":[25,30]
        })).collect::<Vec<_>>();
        let sample = json!({"format":"xgc-s6-1","run":"stages-1.log","pid":12,"binary":"a".repeat(64),"log":"c".repeat(64),"refresh":16,"frames":frames});
        assert!(Report::parse(sample.to_string().as_bytes()).is_ok());
        for (pointer, value) in [
            ("/frames/1/present_id", json!(1)),
            ("/frames/0/pixel", json!([15, 10])),
            ("/frames/1/after_queue", json!(null)),
            ("/frames/3/submit", json!(u64::MAX)),
            ("/binary", json!("")),
            ("/run", json!("continuous-1.log")),
            ("/refresh", json!(u64::MAX)),
        ] {
            let mut changed = sample.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            assert!(
                Report::parse(changed.to_string().as_bytes()).is_err(),
                "{pointer}"
            );
        }
    }
}
