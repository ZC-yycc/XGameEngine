//! 固定步独立于绘制计时。每次取走全部追帧数据，不能把上次单步的耗时带到下一帧。
use super::{ms, EditorState, Frame, Stats, Ui, GOLD, MUTED};
use crate::resource_ops::Binding;
use eframe::egui;
use xgc_base::EntityId;

impl Stats {
    pub(in crate::app) fn setup_profile(&self, state: &mut EditorState, visible: bool) {
        if let Some(play) = &mut state.play {
            play.runner.profile_steps(visible && !self.stopped);
            // 渲染失败、窗口在这帧被关闭时也要丢弃未消费的数据。
            let _ = play.runner.take_profile();
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn fixed(&self) -> Option<&xgc_host::FixedProfile> {
        self.current()?.fixed.as_deref()
    }

    pub(super) fn peak_steps(&self) -> Option<usize> {
        self.frames
            .iter()
            .enumerate()
            .filter_map(|(i, f)| Some((i, f.fixed.as_ref()?.total)))
            .max_by_key(|x| x.1)
            .map(|x| x.0)
    }
}

impl Frame {
    pub(super) fn steps(&self, ui: &mut Ui, state: &EditorState) -> Option<(EntityId, Binding)> {
        let Some(p) = self.fixed.as_deref() else {
            ui.colored_label(
                MUTED,
                if self.step.is_none() {
                    "Start Play to profile fixed steps."
                } else {
                    "No fixed steps captured. Record during Play or use Step."
                },
            );
            return None;
        };
        let t = &p.systems;
        let phases = [
            ("Scripts", p.scripts),
            ("Physics", t.physics),
            ("Animation", t.animation),
            ("Game UI", t.interface),
            ("Particles", p.particles),
            ("Audio output", p.audio),
            ("Prepare", t.prepare),
            ("Movement", t.movement),
            ("Hierarchy", t.hierarchy),
            ("Mixer", t.audio),
            ("Requests", p.requests),
            ("Native", p.native),
            ("Parallel", t.parallel),
            ("Other systems", t.other),
        ];
        let peak = phases
            .iter()
            .filter_map(|(label, time)| Some((*label, (*time)?)))
            .max_by_key(|x| x.1);
        let mut locate = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Fixed steps");
            ui.monospace(format!("{}   {:.3} ms", p.count, ms(p.total)));
            if let Some((name, time)) = peak {
                ui.colored_label(GOLD, format!("Peak stage   {name}   {:.3} ms", ms(time)));
            }
        });
        if let Some(h) = &p.slowest {
            ui.horizontal_wrapped(|ui| {
                if let (Some(id), Some(index)) = (h.entity, h.slot) {
                    let slot = Binding::Script(Some(index));
                    let same = state.play_scene_generation() == Some(p.generation)
                        && slot.current(state, id) == Some(&h.path);
                    if ui
                        .add_enabled(same, egui::Button::new("Locate Script"))
                        .on_disabled_hover_text("The scene or script binding changed.")
                        .clicked()
                    {
                        locate = Some((id, slot));
                    }
                    ui.label(format!("#{id}  [{}]", index));
                }
                ui.colored_label(
                    MUTED,
                    format!("Slowest callback   {:?}   {:.3} ms", h.hook, ms(h.duration)),
                );
                let name = h
                    .source
                    .file_name()
                    .and_then(|p| p.to_str())
                    .unwrap_or(&h.path);
                ui.add(egui::Label::new(name).truncate())
                    .on_hover_text(format!("{}\n{}", h.source.display(), h.path));
            });
        }
        let cols = (ui.available_width() / 218.).floor().clamp(1., 5.) as usize;
        let active = phases
            .iter()
            .filter_map(|(label, time)| Some((*label, (*time)?)))
            .collect::<Vec<_>>();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            for row in active.chunks(cols) {
                ui.columns(cols, |cells| {
                    for (cell, &(label, time)) in cells.iter_mut().zip(row) {
                        cell.horizontal(|ui| {
                            ui.colored_label(
                                if peak.is_some_and(|q| q.0 == label) {
                                    GOLD
                                } else {
                                    MUTED
                                },
                                label,
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.monospace(format!("{:.3} ms", ms(time)))
                                        .on_hover_text(format!("{:.1} µs", ms(time) * 1000.));
                                    let (bar, _) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width().max(1.), 4.),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(bar, 1., super::BASE);
                                    let ratio = (time.as_secs_f32()
                                        / p.total.as_secs_f32().max(f32::EPSILON))
                                    .min(1.);
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(
                                            bar.min,
                                            egui::vec2(bar.width() * ratio, bar.height()),
                                        ),
                                        1.,
                                        super::BLUE,
                                    );
                                },
                            );
                        });
                    }
                });
            }
        });
        ui.colored_label(
            MUTED,
            "Only measured stages are shown. Fixed step totals include host overhead.",
        );
        locate
    }
}
