//! 横轴始终按实际捕获顺序排布。缺项占位，既不插值也不改变其他模块的帧号。
use super::{ms, Frame, History, Ui, BASE, BLUE, GOLD, MUTED};
use eframe::egui;

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
enum Metric {
    #[default]
    Submit,
    Interval,
    Fixed,
    Scripts,
    Physics,
    Animation,
    Gpu,
    Read,
    Decode,
    Upload,
    Draw,
    Memory,
}

impl Metric {
    fn label(self) -> &'static str {
        match self {
            Self::Submit => "CPU submit (ms)",
            Self::Interval => "Frame interval (ms)",
            Self::Fixed => "Fixed steps (ms)",
            Self::Scripts => "Scripts (ms)",
            Self::Physics => "Physics (ms)",
            Self::Animation => "Animation (ms)",
            Self::Gpu => "GPU span (ms)",
            Self::Read => "Model read (ms)",
            Self::Decode => "Decode (ms)",
            Self::Upload => "Upload (ms)",
            Self::Draw => "Draw calls",
            Self::Memory => "Model cache (MiB)",
        }
    }

    fn measure(self, f: &Frame, scene: bool) -> Option<f64> {
        Some(match self {
            Self::Submit => ms(f.submission),
            Self::Interval => ms(f.interval?),
            Self::Fixed => ms(f.fixed.as_ref()?.total),
            Self::Scripts => ms(f.fixed.as_ref()?.scripts?),
            Self::Physics => ms(f.fixed.as_ref()?.systems.physics?),
            Self::Animation => ms(f.fixed.as_ref()?.systems.animation?),
            Self::Gpu => ms(f.gpu.as_ref()?.as_ref().ok()?.span),
            Self::Read | Self::Decode | Self::Upload => {
                let models = f.assets.as_ref()?;
                let row = match self {
                    Self::Read => &models.read,
                    Self::Decode => &models.decode,
                    _ => &models.upload,
                };
                (row.count > 0).then(|| ms(row.total))?
            }
            Self::Draw => (if scene { f.scene } else { f.game })?.stats.draw_calls as f64,
            Self::Memory => f.bytes as f64 / (1024. * 1024.),
        })
    }

    fn format(self, value: f64) -> String {
        if self == Self::Draw {
            format!("{value:.0}")
        } else {
            format!("{value:.3}")
        }
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Chart {
    metric: Metric,
    range: Option<(usize, usize)>,
    #[serde(skip)]
    drag: Option<(usize, usize)>,
    #[serde(skip)]
    pub omit_steps: bool,
    #[serde(skip)]
    pub omit_models: bool,
}

impl Chart {
    pub fn reset(&mut self) {
        self.range = None;
        self.drag = None;
    }

    pub(super) fn bounds(&self, count: usize) -> (usize, usize) {
        self.range.unwrap_or((0, count - 1))
    }

    fn zoom(&mut self, count: usize, selected: usize, size: usize) {
        self.drag = None;
        let size = size.clamp(1, count);
        let first = selected.saturating_sub(size / 2).min(count - size);
        self.range = (size < count).then_some((first, first + size - 1));
    }

    pub fn modules(&mut self, ui: &mut Ui) {
        ui.menu_button("Modules", |ui| {
            ui.strong("Record on the next frame");
            ui.label("Viewport and camera counters are always included.");
            let mut fixed = !self.omit_steps;
            let mut models = !self.omit_models;
            ui.checkbox(&mut fixed, "Fixed steps and scripts");
            ui.checkbox(&mut models, "Model reads, decode and upload");
            self.omit_steps = !fixed;
            self.omit_models = !models;
            ui.separator();
            ui.label("Use Capture GPU for one frame of timestamp queries.");
            ui.colored_label(MUTED, "Script callbacks are timed without call stacks.");
        });
    }

    fn selector(&mut self, ui: &mut Ui) {
        use Metric::*;
        egui::ComboBox::from_id_salt("profile-metric")
            .width(152.)
            .height(318.)
            .selected_text(self.metric.label())
            .show_ui(ui, |ui| {
                for kind in [
                    Submit, Interval, Fixed, Scripts, Physics, Animation, Gpu, Read, Decode,
                    Upload, Draw, Memory,
                ] {
                    ui.selectable_value(&mut self.metric, kind, kind.label());
                }
            });
    }
}

impl History {
    #[cfg(test)]
    pub(in crate::app) fn visible_ids(&self) -> Vec<u64> {
        let (a, b) = self.chart.bounds(self.frames.len());
        (a..=b).map(|i| self.frames[i].id).collect()
    }
    fn peak(&self, metric: Metric) -> Option<(usize, f64)> {
        let (first, last) = self.chart.bounds(self.frames.len());
        (first..=last)
            .filter_map(|i| Some((i, metric.measure(&self.frames[i], self.scene)?)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    pub(super) fn timeline(&mut self, ui: &mut Ui) {
        let count = self.frames.len();
        let (first, last) = self.chart.bounds(count);
        let size = last + 1 - first;
        let mut choose = false;
        let mut pos = self.selected.unwrap_or(last);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Selected frame");
            if ui
                .add_enabled(pos > first, egui::Button::new("Previous"))
                .clicked()
            {
                pos -= 1;
                choose = true;
            }
            if ui
                .add_enabled(pos < last, egui::Button::new("Next"))
                .clicked()
            {
                pos += 1;
                choose = true;
            }
            ui.colored_label(MUTED, format!("Sample {} of {count}", pos + 1));
            ui.separator();
            self.chart.selector(ui);
            for (kind, label) in [
                (Metric::Fixed, "Peak Steps"),
                (Metric::Submit, "Peak Submit"),
            ] {
                let peak = self.peak(kind);
                if ui
                    .add_enabled(peak.is_some(), egui::Button::new(label))
                    .on_hover_text(format!("Select the highest {} in this range", kind.label()))
                    .clicked()
                {
                    pos = peak.unwrap().0;
                    choose = true;
                }
            }
            ui.separator();
            for (label, target) in [
                ("Zoom In", size.div_ceil(2)),
                ("Zoom Out", (size * 2).min(count)),
                ("All Frames", count),
            ] {
                if ui
                    .add_enabled(target != size, egui::Button::new(label))
                    .clicked()
                {
                    self.chart.zoom(count, pos, target);
                    choose = true;
                }
            }
        });
        let range = self.chart.bounds(count);
        let peak = self.peak(self.chart.metric);
        if let Some(index) = self
            .chart
            .plot(ui, &self.frames, range, pos, self.scene, peak)
        {
            choose = true;
            pos = index;
        }
        if choose {
            self.selected = Some(pos);
        }
    }
}

impl Chart {
    fn plot(
        &mut self,
        ui: &mut Ui,
        frames: &std::collections::VecDeque<Frame>,
        range: (usize, usize),
        mut pos: usize,
        scene: bool,
        peak: Option<(usize, f64)>,
    ) -> Option<usize> {
        let (first, last) = range;
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(1.), 44.),
            egui::Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2., BASE);
        let stride = rect.width() / (last + 1 - first) as f32;
        let index = |x: f32| first + (((x - rect.left()) / stride) as usize).min(last - first);
        let x = |i: usize| rect.left() + (i - first) as f32 * stride;
        let mut chosen = None;
        if response.is_pointer_button_down_on()
            && ui.input(|i| i.modifiers.shift && i.pointer.primary_pressed())
        {
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                self.drag = Some((index(origin.x), index(origin.x)));
            }
        }
        if let Some(cursor) = response.interact_pointer_pos() {
            pos = index(cursor.x);
            if let Some((_, end)) = &mut self.drag {
                *end = pos;
            }
            chosen = Some(pos);
        }
        if ui.input(|i| !i.focused || i.key_pressed(egui::Key::Escape)) {
            self.drag = None;
        }
        if let Some((a, b)) = self.drag {
            let (low, high) = (a.min(b), a.max(b));
            if response.drag_stopped() {
                self.range = Some((low, high));
                self.drag = None;
                chosen = Some(b);
            } else if !response.is_pointer_button_down_on() {
                self.drag = None;
            }
        }
        let max = peak.map_or(0., |p| p.1);
        let mut samples = 0;
        for (i, frame) in frames.iter().enumerate().take(last + 1).skip(first) {
            let left = x(i);
            let right = left + (stride - 1.).max(1.);
            let value = self.metric.measure(frame, scene);
            if i == pos {
                painter.line_segment(
                    [
                        egui::pos2(left, rect.top() + 1.),
                        egui::pos2(right, rect.top() + 1.),
                    ],
                    egui::Stroke::new(2., GOLD),
                );
            }
            if let Some(value) = value {
                samples += 1;
                let h = rect.height() * (value / max.max(f64::EPSILON)) as f32;
                painter.rect_filled(
                    egui::Rect::from_x_y_ranges(
                        left..=right,
                        rect.bottom() - h.max(1.)..=rect.bottom(),
                    ),
                    0.,
                    if i == pos { GOLD } else { BLUE },
                );
            }
        }
        // 相机绘制数可能整段相同。等高柱会完全遮挡画在底下的选区。
        if let Some((a, b)) = self.drag {
            let selected =
                egui::Rect::from_x_y_ranges(x(a.min(b))..=x(a.max(b) + 1), rect.y_range());
            for region in [
                rect.left()..=selected.left(),
                selected.right()..=rect.right(),
            ] {
                painter.rect_filled(
                    egui::Rect::from_x_y_ranges(region, rect.y_range()),
                    0.,
                    BASE.linear_multiply(0.65),
                );
            }
            painter.rect_stroke(selected.shrink(1.), 1., egui::Stroke::new(2., GOLD));
        }
        let hover = response.hover_pos().map(|p| index(p.x));
        if let Some(i) = hover {
            let f = &frames[i];
            let value = self
                .metric
                .measure(f, scene)
                .map(|v| self.metric.format(v))
                .unwrap_or_else(|| "No sample".into());
            response.on_hover_text(format!(
                "Frame {}   {}   {value}\nDrag to inspect. Shift-drag to zoom.",
                f.id,
                self.metric.label()
            ));
        }
        ui.horizontal_wrapped(|ui| {
            let (lo, hi) = self.drag.map_or(range, |(a, b)| (a.min(b), a.max(b)));
            ui.colored_label(
                MUTED,
                format!("Frames #{} – #{}", frames[lo].id, frames[hi].id),
            );
            if self.drag.is_some() {
                ui.colored_label(GOLD, "Release to zoom");
                ui.colored_label(MUTED, "Esc to cancel");
                return;
            }
            if let Some((i, value)) = peak {
                if ui
                    .small_button(format!(
                        "Peak {}   #{}",
                        self.metric.format(value),
                        frames[i].id
                    ))
                    .on_hover_text("Select the highest sample in this range")
                    .clicked()
                {
                    chosen = Some(i);
                }
                let measured = self
                    .metric
                    .measure(&frames[pos], scene)
                    .map(|v| self.metric.format(v))
                    .unwrap_or_else(|| "No sample".into());
                ui.label(format!("Selected   {measured}"));
                if samples < last + 1 - first {
                    ui.colored_label(MUTED, format!("{samples} sampled"));
                }
            } else {
                ui.colored_label(GOLD, "No samples in range");
            }
            if ui.available_rect_before_wrap().width() > 140. {
                ui.colored_label(MUTED, "Shift-drag to zoom");
            }
        });
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::Chart;

    #[test]
    fn profile_range_zoom_keeps_selection_and_resets_at_edges() {
        let mut chart = Chart::default();
        for n in [1, 2, 3, 17, 180] {
            for selected in 0..n {
                for size in [1, 2, 3, 30, 45, 90, 180] {
                    chart.zoom(n, selected, size);
                    let (a, b) = chart.bounds(n);
                    assert!(a <= selected && selected <= b && b < n);
                    assert_eq!(b + 1 - a, n.min(size));
                }
            }
        }
        chart.zoom(180, 78, 2);
        chart.reset();
        assert_eq!(chart.bounds(3), (0, 2));
    }
}
