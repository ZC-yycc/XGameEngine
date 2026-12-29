//! 预览时钟只属于当前候选。拖动时停在指定秒，末端不取模，隐藏后不补算时间。
use super::{egui, Mesh, Ui, BLUE, MUTED};
use crate::app::theme::{tool, Icon};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Timeline {
    clip: Option<usize>,
    time: f32,
    last: Option<f64>,
}

impl Timeline {
    pub(super) fn pause(&mut self) {
        self.last = None;
    }

    pub(super) fn sample<'a>(&self, mesh: &'a Mesh) -> Option<(&'a str, f32)> {
        let clip = mesh.animations.as_ref()?.clips.get(self.clip?)?;
        Some((&clip.name, self.time))
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, mesh: &Mesh) -> bool {
        let Some(set) = mesh.animations.as_ref().filter(|s| !s.clips.is_empty()) else {
            return false;
        };
        let before = (self.clip, self.time);
        let now = ui.input(|i| i.time);
        let mut choice = self.clip;
        egui::ScrollArea::horizontal()
            .id_salt("model-clips")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(self.clip.is_none(), "Rest pose")
                        .clicked()
                    {
                        choice = None;
                    }
                    for (index, clip) in set.clips.iter().enumerate() {
                        let unique = !clip.name.is_empty()
                            && set.clips[..index].iter().all(|c| c.name != clip.name);
                        let active = unique
                            && clip.duration.is_finite()
                            && clip.duration > 0.
                            && (mesh.skin.is_some()
                                || (mesh.morph.is_some() && !clip.weights.is_empty()));
                        let label = if clip.name.is_empty() {
                            "Unnamed"
                        } else {
                            &clip.name
                        };
                        let button = ui
                            .add_enabled(
                                active,
                                egui::Button::new(label).selected(self.clip == Some(index)),
                            )
                            .on_hover_text(format!("{}    {:.3} s", clip.name, clip.duration))
                            .on_disabled_hover_text(if !unique {
                                "Requires a unique clip name"
                            } else {
                                "No playable skin or morph track"
                            });
                        if button.clicked() {
                            choice = Some(index);
                        }
                    }
                });
            });
        if choice != self.clip {
            self.clip = choice;
            self.time = 0.;
            self.pause();
        }
        let Some(clip) = self.clip.and_then(|i| set.clips.get(i)) else {
            ui.colored_label(
                MUTED,
                "Select a clip to preview. Apply Model changes only the mesh.",
            );
            return before != (self.clip, self.time);
        };
        if let Some(then) = self.last {
            self.time = (self.time + (now - then).max(0.) as f32).rem_euclid(clip.duration);
            self.last = Some(now);
        }
        ui.horizontal(|ui| {
            let running = self.last.is_some();
            let (icon, label) = if running {
                (Icon::Pause, "Pause clip")
            } else {
                (Icon::Play, "Play clip")
            };
            if tool(ui, icon, label, BLUE, running)
                .on_hover_text("Preview only. Apply Model keeps the scene animation settings.")
                .clicked()
            {
                self.last = (!running).then_some(now);
            }
            ui.spacing_mut().slider_width = (ui.available_width() - 124.).max(64.);
            let slider = ui
                .add(
                    egui::Slider::new(&mut self.time, 0.0..=clip.duration)
                        .show_value(false)
                        .smart_aim(false),
                )
                .on_hover_text("Scrub clip in seconds");
            if slider.changed() || slider.dragged() || slider.clicked() {
                self.pause();
            }
            ui.label(format!("{:.2} / {:.2} s", self.time, clip.duration));
        });
        if self.last.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        before != (self.clip, self.time)
    }
}
