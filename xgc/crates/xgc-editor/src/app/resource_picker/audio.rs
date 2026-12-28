//! 设备流归当前选择所有。换条目、刷新或关闭弹窗时释放，绝不借用 Play 的混音器。
use super::warning;
use crate::app::theme::*;
use crate::resource_ops::AudioPreview;
use eframe::egui::{self, pos2, vec2, Ui};

#[derive(Default)]
pub(super) struct Audition {
    player: Option<xgc_host::ClipPlayer>,
    error: Option<String>,
}

impl Audition {
    pub(super) fn draw(&mut self, ui: &mut Ui, audio: &AudioPreview) {
        if self.player.as_ref().is_some_and(|p| p.is_finished()) {
            self.player = None;
        }
        let clip = &audio.clip;
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 56.), egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
        let wave = rect.shrink(5.);
        let progress = self.player.as_ref().map_or(0., |p| p.progress());
        let cursor = wave.left() + progress * wave.width();
        let center = wave.center().y;
        // 仅显示时归一化，低电平音效也能看清起音。真实峰值单独标明。
        let max = audio.peaks.iter().copied().fold(0.0_f32, f32::max);
        for (i, peak) in audio.peaks.iter().enumerate() {
            let x = wave.left() + (i as f32 + 0.5) * wave.width() / audio.peaks.len() as f32;
            let h = (peak / max.max(f32::MIN_POSITIVE) * wave.height() * 0.5).max(0.5);
            painter.vline(
                x,
                center - h..=center + h,
                egui::Stroke::new(1., if x < cursor { GREEN } else { BLUE }),
            );
        }
        if self.player.is_some() {
            painter.line_segment(
                [pos2(cursor, wave.top()), pos2(cursor, wave.bottom())],
                egui::Stroke::new(1.5, INK),
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(30));
        }
        response.on_hover_text(format!(
            "各声道峰值包络 · {} 帧 · 仅显示时归一化",
            clip.frames()
        ));
        ui.horizontal(|ui| {
            if self.player.is_some() {
                if tool(ui, Icon::Stop, "停止试听", AXES[0], false).clicked() {
                    self.player = None;
                }
            } else if tool(ui, Icon::Play, "试听", GREEN, false)
                .on_hover_text("按原速试听一次，不套用实体音量、循环或空间衰减")
                .clicked()
            {
                self.error = None;
                match xgc_host::play_clip(clip) {
                    Ok(player) => self.player = Some(player),
                    Err(e) => self.error = Some(format!("无法试听 · {e}")),
                }
                ui.ctx().request_repaint();
            }
            ui.label(format!(
                "{:.3} 秒 · {} Hz · {} 声道",
                clip.duration(),
                clip.sample_rate,
                clip.channels
            ));
            let level = if max > 0. {
                format!("{:.1} dBFS", 20. * max.log10())
            } else {
                "静音".into()
            };
            ui.colored_label(if max > 1. { GOLD } else { MUTED }, level)
                .on_hover_text("数字峰值");
        });
        if let Some(err) = &self.error {
            warning(ui, err);
        }
    }
}
