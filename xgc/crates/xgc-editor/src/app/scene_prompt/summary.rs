//! 只显示发起确认时的草稿差异。
use super::{display_path, theme::*, EditorState};
use crate::{app::project::Location, scene_ops::draft::Summary};
use eframe::egui::{self, Ui};

impl Summary {
    pub(super) fn show(&self, ui: &mut Ui, state: &EditorState, location: Option<&Location>) {
        if let (Some(loc), Some(name)) = (location, state.project_name()) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(MUTED, loc.kind);
                ui.strong(name);
            });
            ui.add(egui::Label::new(&loc.path).wrap().selectable(true));
        }
        if let Some(path) = state.path() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(MUTED, "Current scene");
                if let Some(scene) = state.current_scene() {
                    ui.strong(scene);
                } else {
                    ui.strong(display_path(path));
                }
            });
        } else {
            ui.strong("Untitled scene");
            ui.label(format!("Objects  {}", self.added));
        }
        if self.available {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(MUTED, "Objects");
                ui.label(format!("Added  {}", self.added));
                ui.label(format!("Changed  {}", self.changed));
                ui.label(format!("Removed  {}", self.removed));
                if self.environment {
                    ui.colored_label(GOLD, "Environment changed");
                }
            });
        }
    }
}
