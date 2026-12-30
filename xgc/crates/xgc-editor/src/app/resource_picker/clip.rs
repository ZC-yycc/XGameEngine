//! 只采样剪辑的局部轨道，不运行脚本或修改世界中的 Animator。
use super::{egui, Ui, BLUE, MUTED};
use xgc_sim::AnimationClip;

#[derive(Default)]
pub(super) struct Timeline {
    time: f32,
    channel: usize,
    keys: Vec<f32>,
}

impl Timeline {
    pub(super) fn draw(&mut self, ui: &mut Ui, clip: &AnimationClip) {
        let names = ["Position", "Rotation", "Scale"];
        let counts = [
            clip.translation.len(),
            clip.rotation.len(),
            clip.scale.len(),
        ];
        if self.keys.is_empty() {
            self.keys = crate::app::clip_graph::key_times(clip);
            self.channel = counts.iter().position(|n| *n > 0).unwrap_or(0);
        }
        let points = &self.keys;
        let time = &mut self.time;
        ui.add(egui::Label::new(egui::RichText::new(&clip.name).strong()).truncate())
            .on_hover_text(&clip.name);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(BLUE, format!("{:.3} / {:.3} s", time, clip.duration));
            let back = points.iter().rev().find(|&&t| t < *time);
            let next = points.iter().find(|&&t| t > *time);
            if ui
                .add_enabled(back.is_some(), egui::Button::new("Previous Key"))
                .clicked()
            {
                *time = *back.unwrap();
            }
            if ui
                .add_enabled(next.is_some(), egui::Button::new("Next Key"))
                .clicked()
            {
                *time = *next.unwrap();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (i, count) in counts.into_iter().enumerate().filter(|(_, n)| *n > 0) {
                ui.selectable_value(
                    &mut self.channel,
                    i,
                    format!(
                        "{}  ·  {count} {}",
                        names[i],
                        if count == 1 { "key" } else { "keys" }
                    ),
                );
            }
            let pose = crate::app::clip_graph::sample(clip, *time);
            let values = crate::app::clip_graph::components(&pose, self.channel);
            ui.monospace(
                values
                    .iter()
                    .map(|n| format!("{n:.3}"))
                    .collect::<Vec<_>>()
                    .join("   "),
            )
            .on_hover_text(if self.channel == 1 {
                "Rotation XYZW"
            } else {
                "XYZ"
            });
        });
        crate::app::clip_graph::graph(ui, clip, points, self.channel, time);
        ui.colored_label(
            MUTED,
            "Local pose only. Applying resets playback time and base pose.",
        );
    }
}
