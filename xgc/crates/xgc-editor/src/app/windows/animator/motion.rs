//! 只能查看已采集的角色快照。历史游标不改写播放世界，也不推进 Lua 或物理。
use super::{egui, EditorState, EntityId, Ui, GOLD, GREEN, MUTED};
use crate::play::motion::Sample;
use std::collections::VecDeque;
use xgc_base::EntityKey;

#[derive(Default)]
pub(super) struct Cursor {
    pub open: bool,
    step: Option<u64>,
}

impl Cursor {
    pub(super) fn draw(&mut self, ui: &mut Ui, state: &EditorState, id: EntityId, key: EntityKey) {
        let Some(play) = &state.play else {
            self.step = None;
            ui.colored_label(
                MUTED,
                "Select the character before Play to record its last 300 steps.",
            );
            return;
        };
        let Some(frames) = play.motion.frames(id, key) else {
            self.step = None;
            ui.colored_label(MUTED, "Run one step with this character selected.");
            return;
        };
        let last = frames.back().unwrap().step;
        let first = frames.front().unwrap().step;
        if !state.is_paused() {
            self.step = None;
        }
        let mut n = self.step.unwrap_or(last).clamp(first, last);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    state.is_paused() && n > first,
                    egui::Button::new("Previous Sample"),
                )
                .clicked()
            {
                n -= 1;
            }
            if ui
                .add_enabled(
                    state.is_paused() && n < last,
                    egui::Button::new("Next Sample"),
                )
                .clicked()
            {
                n += 1;
            }
            if ui
                .add_enabled(n < last, egui::Button::new("Latest"))
                .clicked()
            {
                n = last;
            }
            if first < last {
                ui.add_enabled(
                    state.is_paused(),
                    egui::Slider::new(&mut n, first..=last).show_value(false),
                );
            }
            if n == last {
                ui.colored_label(GREEN, format!("Sample   {last}"));
            } else {
                ui.colored_label(GOLD, format!("Sample   {n}   /   {last}"));
            }
            if !state.is_paused() {
                ui.colored_label(MUTED, "Pause to review");
            }
        });
        self.step = (n < last).then_some(n);
        let index = (n - first) as usize;
        let s = &frames[index];
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("character-sample")
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                if ui.available_width() >= 850. {
                    ui.columns(3, |cols| {
                        input(&mut cols[0], s);
                        physics(&mut cols[1], s);
                        animation(&mut cols[2], s, frames, index);
                    });
                } else {
                    input(ui, s);
                    ui.separator();
                    physics(ui, s);
                    ui.separator();
                    animation(ui, s, frames, index);
                }
            });
    }
}

fn pair(ui: &mut Ui, title: &str, value: impl Into<egui::WidgetText>) {
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(MUTED, title);
        ui.label(value);
    });
}

fn input(ui: &mut Ui, s: &Sample) {
    ui.strong("Script input");
    if s.input.paused {
        ui.colored_label(GOLD, "Game paused");
    }
    if s.input.axes.is_empty() && s.input.actions.is_empty() {
        ui.colored_label(MUTED, "No mapped input");
    }
    for (name, v) in &s.input.axes {
        pair(ui, name, format!("{v:.3}"));
    }
    for (name, a) in &s.input.actions {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MUTED, name);
            if a.pressed {
                ui.colored_label(GREEN, "Pressed");
            }
            if a.released {
                ui.colored_label(GOLD, "Released");
            }
            ui.label(if a.down { "Down" } else { "Up" });
        });
    }
}

fn xyz([x, y, z]: [f32; 3]) -> String {
    format!("{x:.3}   {y:.3}   {z:.3}")
}

fn physics(ui: &mut Ui, s: &Sample) {
    let c = &s.controller;
    ui.horizontal_wrapped(|ui| {
        ui.strong("Character");
        ui.colored_label(
            if c.grounded { GREEN } else { GOLD },
            if c.grounded { "Grounded" } else { "Airborne" },
        );
        if c.sliding_down_slope {
            ui.colored_label(GOLD, "Sliding");
        }
    });
    pair(ui, "Position", xyz(s.position));
    if let Some(v) = s.velocity {
        pair(ui, "Velocity", xyz(v));
        if let Some(next) = s
            .next_velocity
            .filter(|next| next.iter().zip(v).any(|(a, b)| (*a - b).abs() > 0.0005))
        {
            pair(ui, "Velocity at end", xyz(next));
        }
        pair(
            ui,
            "Horizontal speed",
            format!("{:.3} m/s", v[0].hypot(v[2])),
        );
    } else {
        ui.colored_label(GOLD, "Missing Velocity component");
    }
    pair(
        ui,
        "Ground normal",
        if c.grounded {
            xyz(c.ground_normal)
        } else {
            "No ground contact".into()
        },
    );
    pair(
        ui,
        "Capsule",
        format!("Height {:.2} m   Radius {:.2} m", c.height, c.radius),
    );
}

fn animation(ui: &mut Ui, s: &Sample, frames: &VecDeque<Sample>, index: usize) {
    ui.horizontal_wrapped(|ui| {
        ui.strong("Animator");
        if let Some(name) = &s.state {
            ui.colored_label(GREEN, name);
        }
        ui.label(format!("Clip   {}   {:.3} s", s.clip, s.time));
    });
    if let Some((from, alpha)) = &s.fade {
        pair(
            ui,
            "Fade",
            format!(
                "{from} {:.0}% → {} {:.0}%",
                (1. - alpha) * 100.,
                s.clip,
                alpha * 100.
            ),
        );
    }
    for (name, value) in &s.parameters {
        pair(ui, name, format!("{value:.3}"));
    }
    for (name, clip, weight) in &s.layers {
        pair(ui, name, format!("{clip}   {:.0}%", weight * 100.));
    }
    ui.strong("Events");
    let latest = frames.range(..=index).rev().find(|s| !s.emitted.is_empty());
    if let Some(frame) = latest {
        for event in &frame.emitted {
            pair(ui, "Emitted", format!("{event}   Step {}", frame.step));
        }
    } else {
        ui.colored_label(MUTED, "No recorded events");
    }
    if let Some(frame) = frames
        .range(..=index)
        .rev()
        .find(|s| !s.input.handled.is_empty())
    {
        for event in &frame.input.handled {
            pair(
                ui,
                "Lua handled",
                format!("{}   Step {}", event.name, frame.step),
            );
        }
    }
}
