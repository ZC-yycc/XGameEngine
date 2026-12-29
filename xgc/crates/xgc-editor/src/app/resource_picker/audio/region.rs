//! 区间按源帧保存。波形、刻度和播放头使用同一坐标，不按编辑器帧间隔估算时间。
use super::{egui, pos2, vec2, AudioPreview, Ui, BLUE, FIELD, GOLD, GREEN, INK, MUTED};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Region {
    pub span: Range<usize>,
    pub cursor: usize,
    anchor: Option<egui::Pos2>,
}

impl Region {
    fn edit(
        ui: &mut Ui,
        label: &str,
        frame: &mut usize,
        limits: std::ops::RangeInclusive<usize>,
        rate: f64,
    ) -> bool {
        ui.label(label);
        let mut value = *frame as f64 / rate;
        let edit = egui::DragValue::new(&mut value)
            .speed(0.001f64.max(1. / rate))
            .range(*limits.start() as f64 / rate..=*limits.end() as f64 / rate)
            .fixed_decimals(3)
            .update_while_editing(false)
            .suffix(" s");
        // 数字切到文本模式时后缀会消失。固定输入区宽度，避免后一个端点移动到鼠标下方。
        let changed = ui
            .add_sized(vec2(94., 23.), edit)
            .on_hover_text(format!("Source frame {}", *frame))
            .changed();
        if changed {
            *frame = ((value * rate).round() as usize).clamp(*limits.start(), *limits.end());
        }
        changed
    }

    pub fn draw(&mut self, ui: &mut Ui, audio: &AudioPreview, peak: f32) -> bool {
        let count = audio.clip.frames();
        let rate = audio.clip.sample_rate as f64;
        if self.span.is_empty() || self.span.end > count {
            self.span = 0..count;
            self.cursor = 0;
        }
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), 85.),
            egui::Sense::click_and_drag(),
        );
        let wave = egui::Rect::from_min_max(rect.min + vec2(6., 6.), rect.max - vec2(6., 23.));
        let mut reset = false;
        // 松开帧 egui 已清除 press_origin，最后一次更新仍要从原来的按下点量区间。
        let primary = egui::PointerButton::Primary;
        if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
            self.anchor = ui.input(|i| i.pointer.press_origin());
        }
        if response.dragged_by(primary) || response.drag_stopped_by(primary) || response.clicked() {
            let at = |p: egui::Pos2| {
                ((f64::from((p.x - wave.left()) / wave.width()).clamp(0., 1.) * count as f64)
                    .round() as usize)
                    .min(count)
            };
            if let Some(point) = response.interact_pointer_pos() {
                let end = at(point);
                let origin = self.anchor.map_or(end, at);
                let a = origin.min(end).min(count - 1);
                self.span = if origin == end || response.clicked() {
                    a..count
                } else {
                    a..origin.max(end)
                };
                reset = true;
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.anchor = None;
        }
        ui.horizontal_wrapped(|ui| {
            let last = self.span.end - 1;
            reset |= Self::edit(ui, "In", &mut self.span.start, 0..=last, rate);
            reset |= Self::edit(
                ui,
                "Out",
                &mut self.span.end,
                self.span.start + 1..=count,
                rate,
            );
            if ui.button("Full clip").clicked() {
                self.span = 0..count;
                reset = true;
            }
        });
        if reset {
            self.cursor = self.span.start;
        }
        let seconds = |i: usize| i as f64 / rate;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(INK, format!("Cursor {:.3} s", seconds(self.cursor)));
            ui.colored_label(BLUE, format!("Range {:.3} s", seconds(self.span.len())))
                .on_hover_text(format!(
                    "Source frames {} to {} (exclusive)",
                    self.span.start, self.span.end
                ));
            ui.colored_label(MUTED, "Click to start here or drag to select");
        });
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4., FIELD);
        let x = |index: usize| wave.left() + wave.width() * (index as f64 / count as f64) as f32;
        let selected = egui::Rect::from_min_max(
            pos2(x(self.span.start), wave.top()),
            pos2(x(self.span.end), wave.bottom()),
        );
        painter.rect_filled(selected, 0., BLUE.linear_multiply(0.12));
        let center = wave.center().y;
        // 峰值只在显示时归一化，试听强度保留实际值。最后一列可能不足一个整块。
        let stride = count.div_ceil(384);
        for (i, value) in audio.peaks.iter().enumerate() {
            let frame = (i * stride + (count - i * stride).min(stride) / 2).min(count - 1);
            let h = (value / peak.max(f32::MIN_POSITIVE) * wave.height() * 0.5).max(0.5);
            let color = if !self.span.contains(&frame) {
                MUTED.gamma_multiply(0.65)
            } else if frame < self.cursor {
                GREEN
            } else {
                BLUE
            };
            painter.vline(
                x(frame),
                center - h..=center + h,
                egui::Stroke::new(1.2, color),
            );
        }
        let ticks = if wave.width() > 360. { 4 } else { 2 };
        for i in 0..=ticks {
            let px = wave.left() + wave.width() * i as f32 / ticks as f32;
            let align = if i == 0 {
                egui::Align2::LEFT_CENTER
            } else if i == ticks {
                egui::Align2::RIGHT_CENTER
            } else {
                egui::Align2::CENTER_CENTER
            };
            painter.vline(
                px,
                wave.bottom()..=wave.bottom() + 4.,
                egui::Stroke::new(1., MUTED),
            );
            painter.text(
                pos2(px, rect.bottom() - 10.),
                align,
                format!("{:.3} s", seconds(count) * i as f64 / ticks as f64),
                egui::FontId::proportional(11.),
                MUTED,
            );
        }
        for edge in [selected.left(), selected.right()] {
            painter.vline(edge, wave.y_range(), egui::Stroke::new(1., GOLD));
            painter.rect_filled(
                egui::Rect::from_center_size(pos2(edge, wave.top()), vec2(5., 6.)),
                1.,
                GOLD,
            );
        }
        painter.vline(x(self.cursor), wave.y_range(), egui::Stroke::new(1.5, INK));
        response
            .on_hover_cursor(egui::CursorIcon::Crosshair)
            .on_hover_text(format!(
                "Channel peaks over {count} frames. Normalized for display only."
            ));
        reset
    }
}
