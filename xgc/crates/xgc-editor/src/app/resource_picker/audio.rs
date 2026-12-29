//! 原音和参数试听都使用独立设备流。播放位置来自设备回调，不借用 Play 的混音器。
use super::warning;
use crate::{
    app::theme::*,
    resource_ops::{AudioPreview, Binding, Library, Preview},
    EditorState,
};
use eframe::egui::{self, pos2, vec2, Ui};
use xgc_base::EntityId;
use xgc_host::ClipPlayer;
use xgc_world::AudioSource;

pub(super) fn source(state: &EditorState, id: EntityId) -> Option<&AudioSource> {
    state.world().get(state.world().key(id)?)
}

fn play(audio: &AudioPreview, source: Option<&AudioSource>) -> Result<ClipPlayer, String> {
    let (volume, pitch, looping) =
        source.map_or((1., 1., false), |s| (s.volume, s.pitch, s.looping));
    xgc_host::play_clip(audio.clip.clone(), volume, pitch, looping)
}

fn summary(s: &AudioSource) -> String {
    let volume = xgc_world::audio_volume(s.volume);
    let gain = if volume == 0. {
        "Muted".to_owned()
    } else if volume < 0.01 {
        "<1%".to_owned()
    } else if volume > 0.99 && volume < 1. {
        ">99%".to_owned()
    } else {
        format!("{:.0}%", volume * 100.)
    };
    format!(
        "{gain}    {:.2}×    {}",
        xgc_sim::audio_pitch(s.pitch),
        if s.looping { "Loop" } else { "Once" }
    )
}

const PARAMETERS: &str = "Preview volume, pitch and loop without bus or distance attenuation";

#[derive(Default)]
pub(in crate::app) struct SourceAudition {
    current: Option<(EntityId, AudioSource, ClipPlayer)>,
    visible: bool,
    error: Option<(EntityId, String, String)>,
}

impl SourceAudition {
    pub(in crate::app) fn end_frame(&mut self, state: &EditorState, dialog: bool) {
        // 层级、快捷键和场景切换都能在绘制属性后改变选择，提交帧结束前再核对一次。
        if !std::mem::take(&mut self.visible) || dialog || state.is_playing() {
            *self = Self::default();
            return;
        }
        if self.current.as_ref().is_some_and(|(id, old, _)| {
            state.selected() != Some(*id) || source(state, *id) != Some(old)
        }) {
            self.current = None;
        }
    }

    pub(in crate::app) fn draw(
        &mut self,
        ui: &mut Ui,
        state: &EditorState,
        id: EntityId,
        library: Option<&Library>,
    ) {
        let Some(s) = source(state, id) else {
            return;
        };
        self.visible = true;
        if self
            .current
            .as_ref()
            .is_some_and(|(target, old, p)| *target != id || old != s || p.is_finished())
        {
            self.current = None;
        }
        let path = library.and_then(|l| l.resolve(Binding::Audio, &s.clip));
        ui.horizontal(|ui| {
            if self.current.is_some() {
                if tool(ui, Icon::Stop, "Stop Preview", AXES[0], false).clicked() {
                    self.current = None;
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(30));
            } else if ui
                .add_enabled_ui(path.is_some(), |ui| {
                    tool(ui, Icon::Play, "Preview Source", BLUE, false)
                })
                .inner
                .on_hover_text(PARAMETERS)
                .on_disabled_hover_text("Select a WAV file in the project first")
                .clicked()
            {
                self.error = None;
                if let Some(path) = path {
                    let result = state
                        .preview_resource(Binding::Audio, path)
                        .and_then(|preview| {
                            let Preview::Audio(audio) = preview else {
                                return Err("Not an audio file".into());
                            };
                            play(&audio, Some(s))
                        });
                    match result {
                        Ok(player) => self.current = Some((id, s.clone(), player)),
                        Err(err) => self.error = Some((id, s.clip.clone(), err)),
                    }
                }
            }
            ui.add(egui::Label::new(egui::RichText::new(summary(s)).color(MUTED)).truncate())
                .on_hover_text(PARAMETERS);
        });
        if let Some((_, _, err)) = self
            .error
            .as_ref()
            .filter(|(target, clip, _)| *target == id && *clip == s.clip)
        {
            warning(ui, err);
        }
    }
}

#[derive(Default)]
pub(super) struct Audition {
    player: Option<(bool, ClipPlayer)>,
    error: Option<String>,
}

impl Audition {
    pub(super) fn draw(&mut self, ui: &mut Ui, audio: &AudioPreview, source: Option<&AudioSource>) {
        if self.player.as_ref().is_some_and(|(_, p)| p.is_finished()) {
            self.player = None;
        }
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 56.), egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
        let wave = rect.shrink(5.);
        let progress = self.player.as_ref().map_or(0., |(_, p)| p.progress());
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
        let clip = &audio.clip;
        response.on_hover_text(format!(
            "Channel peaks over {} frames. Normalized for display only.",
            clip.frames()
        ));
        ui.horizontal(|ui| {
            ui.label(format!(
                "{:.3} s    {} Hz    Channels {}",
                clip.duration(),
                clip.sample_rate,
                clip.channels
            ));
            let level = if max > 0. {
                format!("{:.1} dBFS", 20. * max.log10())
            } else {
                "Muted".into()
            };
            ui.colored_label(if max > 1. { GOLD } else { MUTED }, level)
                .on_hover_text("Source peak");
        });
        ui.horizontal(|ui| {
            self.button(ui, audio, None);
            if let Some(params) = source {
                self.button(ui, audio, Some(params));
                ui.add(
                    egui::Label::new(egui::RichText::new(summary(params)).color(MUTED)).truncate(),
                )
                .on_hover_text(PARAMETERS);
            }
        });
        if let Some(err) = &self.error {
            warning(ui, err);
        }
    }

    fn button(&mut self, ui: &mut Ui, audio: &AudioPreview, source: Option<&AudioSource>) {
        let params = source.is_some();
        let active = self
            .player
            .as_ref()
            .is_some_and(|(mode, _)| *mode == params);
        let action = if active {
            tool(ui, Icon::Stop, "Stop Preview", AXES[0], false)
        } else if params {
            tool(ui, Icon::Play, "Preview settings", BLUE, false).on_hover_text(PARAMETERS)
        } else {
            tool(ui, Icon::Play, "Play Original", BLUE, false)
                .on_hover_text("Play once at the original speed")
        };
        if action.clicked() {
            self.error = None;
            self.player = None;
            if !active {
                match play(audio, source) {
                    Ok(player) => self.player = Some((params, player)),
                    Err(e) => self.error = Some(format!("Preview unavailable. {e}")),
                }
            }
            ui.ctx().request_repaint();
        }
    }
}
