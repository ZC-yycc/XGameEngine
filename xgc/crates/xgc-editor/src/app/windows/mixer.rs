//! 只监听 Play 已经混出的单声道样本。隐藏后撤下监听，不能接管游戏的总线配置。
use super::{egui, EditorApp, Tab, Ui, BLUE, FIELD, GOLD, GREEN, INK, MUTED};
use xgc_sim::BusMonitor;
use xgc_world::{audio_volume, AudioBus, AudioSource};
mod distance;

const LABELS: [&str; 4] = ["SFX", "BGM", "Voice", "Direct"];

#[derive(Default)]
pub(super) struct Panel {
    solo: Option<usize>,
    mute: [bool; 4],
    scene: Option<u64>,
    distance: Option<Box<distance::Preview>>,
}

impl Panel {
    fn audible(&self) -> [bool; 4] {
        std::array::from_fn(|i| !self.mute[i] && self.solo.is_none_or(|s| i == s))
    }

    fn switch(&mut self, scene: Option<u64>) {
        if scene.is_none() || self.scene != scene {
            self.scene = scene;
            self.mute.fill(false);
            self.solo = None;
        }
    }

    fn switches(&mut self, ui: &mut Ui, i: usize) {
        ui.add_enabled_ui(self.scene.is_some(), |ui| {
            if ui
                .selectable_label(self.solo == Some(i), "Solo")
                .on_hover_text(format!("Listen to {} only", LABELS[i]))
                .clicked()
            {
                self.solo = (self.solo != Some(i)).then_some(i);
                self.mute[i] = false;
            }
            if ui
                .selectable_label(self.mute[i], "Mute")
                .on_hover_text(format!("Mute {} in the monitor", LABELS[i]))
                .clicked()
            {
                self.mute[i] ^= true;
                if self.solo == Some(i) {
                    self.solo = None;
                }
            }
        });
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn sync_mixer(&mut self, back_to_scene: bool) {
        let visible = !self.immersive && self.windows.visible(Tab::Mixer);
        let blocked = self.prompt.is_some()
            || self.windows.visible(Tab::Resources)
            || self.source_audition.active();
        let panel = &mut self.windows.mixer;
        if !visible
            || panel
                .distance
                .as_ref()
                .is_some_and(|p| !p.current(&self.state))
        {
            panel.distance = None;
        } else if blocked {
            if let Some(p) = &mut panel.distance {
                p.stop();
            }
        }
        if back_to_scene {
            panel.switch(None);
        }
        panel.switch(self.state.play_scene_generation().filter(|_| visible));
        if let Some(session) = &mut self.state.play {
            if session
                .runner
                .listen_to_buses(visible.then(|| panel.audible()))
            {
                self.play_audio.clear();
            }
        }
    }

    pub(super) fn mixer_panel(&mut self, ui: &mut Ui) {
        if let Some(mut page) = self.windows.mixer.distance.take() {
            if page.current(&self.state) {
                if page.draw(ui, self) {
                    self.windows.mixer.distance = Some(page);
                }
                return;
            }
        }
        let state = &self.state;
        let panel = &mut self.windows.mixer;
        panel.switch(state.play_scene_generation());
        let runner = state.play.as_ref().map(|p| &p.runner);
        let monitor = runner.and_then(|r| r.bus_monitor());
        let world = state.world();
        let mix = monitor.map_or_else(|| world.audio_mixer(), |m| m.mix);
        let source = state.selected().and_then(|id| {
            let key = world.key(id)?;
            let src = world.get::<AudioSource>(key)?;
            let voice = monitor.and_then(|m| m.emitters.iter().find(|e| e.0 == id));
            let i = BusMonitor::index(voice.map_or_else(|| src.group(), |e| e.1));
            Some((
                i,
                format!("#{id} {}    {}", state.entity_row(id, key).name, LABELS[i]),
                voice.is_some(),
            ))
        });
        ui.horizontal_wrapped(|ui| {
            ui.strong("Play monitor");
            if let Some(m) = monitor {
                ui.colored_label(
                    if state.is_paused() { GOLD } else { GREEN },
                    format!("Step {}    {} samples", state.play_log.step, m.output.len()),
                );
            } else {
                ui.colored_label(MUTED, "No samples");
                ui.label(if state.is_playing() {
                    "Waiting for next audio step"
                } else {
                    "Start Play to listen"
                });
            }
            if self.game.muted {
                ui.colored_label(GOLD, "Game muted");
            }
            if ui
                .add_enabled(
                    panel.audible() != [true; 4],
                    egui::Button::new("Reset Monitor"),
                )
                .clicked()
            {
                panel.solo = None;
                panel.mute.fill(false);
            }
        });
        if let Some(m) = monitor.filter(|m| m.paused || m.scene_gain != [1.; 2] || m.ui_voices > 0)
        {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    GOLD,
                    if m.paused {
                        "Game paused"
                    } else {
                        "Game running"
                    },
                );
                let [start, end] = m.scene_gain;
                ui.label(format!("Scene gain    {start:.3} to {end:.3}"))
                    .on_hover_text(
                        "Gain on ordinary voices at the first and last sample of this block",
                    );
                ui.colored_label(
                    if m.ui_voices > 0 { GREEN } else { MUTED },
                    format!("UI voices    {}", m.ui_voices),
                )
                .on_hover_text("UI sounds follow SFX and master levels and bypass the pause fade");
            });
        }
        ui.horizontal(|ui| {
            if let Some((_, title, playing)) = &source {
                if !state.is_playing() && ui.button("Distance Preview").clicked() {
                    self.source_audition = Default::default();
                    panel.distance = distance::Preview::open(state).map(Box::new);
                    ui.ctx().request_repaint();
                }
                ui.add(egui::Label::new(egui::RichText::new(title).color(BLUE)).truncate());
                ui.colored_label(
                    MUTED,
                    if *playing {
                        "Playing source"
                    } else {
                        "Source routing"
                    },
                );
                if let Some((m, key)) = monitor.zip(state.selected().and_then(|id| world.key(id))) {
                    if *playing && world.get::<AudioSource>(key).is_some_and(|s| s.spatial) {
                        ui.colored_label(
                            MUTED,
                            format!(
                                "Distance    {:.2}",
                                xgc_sim::audio_distance(
                                    world.audio_emitter_position(key),
                                    m.listener
                                )
                            ),
                        );
                    }
                }
            } else {
                ui.colored_label(MUTED, "Select an audio source to trace its bus.");
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("bus-levels")
            .show(ui, |ui| {
                let wide = ui.available_width() > 660.;
                ui.horizontal(|ui| {
                    cell(ui, "Bus", 76.);
                    cell(ui, "Gain", 46.);
                    cell(ui, "Listen", 112.);
                    cell(ui, "Peak dBFS", 73.);
                    if wide {
                        cell(ui, "RMS dBFS", 71.);
                    }
                    ui.colored_label(MUTED, "Level");
                });
                for (i, name) in LABELS.iter().enumerate() {
                    let focus = source.as_ref().is_some_and(|s| s.0 == i);
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            let gain = mix.group_volume(AudioBus::ALL.get(i).copied());
                            let color = if focus {
                                BLUE
                            } else if panel.audible()[i] {
                                INK
                            } else {
                                MUTED
                            };
                            ui.add_sized(
                                [76., 22.],
                                egui::Label::new(egui::RichText::new(*name).color(color).strong()),
                            )
                            .on_hover_text(if i == 3 {
                                "Sources routed straight to master"
                            } else {
                                "After bus and distance gain, before master"
                            });
                            cell(ui, format!("{gain:.2}"), 46.);
                            ui.allocate_ui(egui::vec2(112., 22.), |ui| {
                                ui.set_min_width(112.);
                                panel.switches(ui, i);
                            });
                            meter(ui, monitor.map(|m| m.channels[i].as_slice()), wide);
                        })
                    });
                }
                ui.separator();
                for (label, pcm) in [
                    ("Master", monitor.and(runner).map(|r| r.audio_samples())),
                    ("Monitor", monitor.map(|m| m.output.as_slice())),
                ] {
                    ui.horizontal(|ui| {
                        cell(ui, label, 76.);
                        cell(
                            ui,
                            if label == "Master" {
                                format!("{:.2}", audio_volume(mix.master))
                            } else {
                                String::new()
                            },
                            46.,
                        );
                        cell(
                            ui,
                            if label == "Master" {
                                "Game mix"
                            } else {
                                "To preview"
                            },
                            112.,
                        );
                        meter(ui, pcm, wide);
                    });
                }
                ui.colored_label(
                    MUTED,
                    "Monitor only. Return to Scene or hide this tab to restore the mix.",
                );
            });
    }
}

fn cell(ui: &mut Ui, label: impl Into<egui::WidgetText>, width: f32) {
    ui.add_sized([width, 22.], egui::Label::new(label).truncate());
}

fn level(samples: &[f32]) -> (f32, f32) {
    let mut peak = 0f32;
    let mut power = 0f64;
    for &v in samples {
        peak = peak.max(v.abs());
        power += f64::from(v).powi(2);
    }
    (peak, (power / samples.len().max(1) as f64).sqrt() as f32)
}
fn db(value: f32) -> String {
    if value == 0. {
        "Silent".into()
    } else {
        format!("{:.1}", 20. * value.log10())
    }
}
fn meter(ui: &mut Ui, samples: Option<&[f32]>, wide: bool) {
    let Some(samples) = samples.filter(|s| !s.is_empty()) else {
        cell(ui, "—", 73.);
        if wide {
            cell(ui, "—", 71.);
        }
        return;
    };
    let (peak, rms) = level(samples);
    cell(ui, db(peak), 73.);
    if wide {
        cell(ui, db(rms), 71.);
    }
    let width = ui.available_width().clamp(48., 780.);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 12.), egui::Sense::hover());
    ui.painter().rect_filled(rect, 2., FIELD);
    let x = |v: f32| ((20. * v.log10() + 60.) / 60.).clamp(0., 1.);
    if x(peak) > 0. {
        let end = rect.left() + width * x(peak);
        ui.painter().rect_filled(
            egui::Rect::from_min_max(rect.min, egui::pos2(end, rect.bottom())),
            2.,
            if peak >= 1. { GOLD } else { GREEN },
        );
        let rms_x = rect.left() + width * x(rms);
        ui.painter()
            .vline(rms_x, rect.y_range(), egui::Stroke::new(2., INK));
    }
    response.on_hover_text(format!(
        "Peak {}    RMS {} dBFS\nScale -60 to 0 dBFS",
        db(peak),
        db(rms)
    ));
}

#[test]
fn bus_monitor_measures_combined_block_including_silence() {
    assert_eq!(level(&[0., 0.]), (0., 0.));
    assert_eq!(level(&[0., -0.5, 0., 0.]), (0.5, 0.25));
    assert_eq!(db(0.5), "-6.0");
}
