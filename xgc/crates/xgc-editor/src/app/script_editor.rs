//! 外部工具的偏好设置面板。
use super::theme::*;
use crate::script_editor::{Format, ScriptEditor};
use eframe::egui::{self, Ui};

impl ScriptEditor {
    pub(super) fn preferences(&mut self, ui: &mut Ui) {
        ui.strong("Script editor");
        ui.colored_label(
            MUTED,
            "Use an executable you trust. Clear the path and save to disable it.",
        );
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.draft.program)
                    .hint_text("Absolute path to executable")
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.message = None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Arguments");
            egui::ComboBox::from_id_salt("script-args")
                .selected_text(self.draft.format.label())
                .width(205.)
                .show_ui(ui, |ui| {
                    for f in [
                        Format::Goto,
                        Format::FilePosition,
                        Format::Line,
                        Format::File,
                    ] {
                        if ui
                            .selectable_value(&mut self.draft.format, f, f.label())
                            .changed()
                        {
                            self.message = None;
                        }
                    }
                });
            ui.label("Lua uses column 1 for the start of a line.");
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.can_save(), egui::Button::new("Save Editor"))
                .on_disabled_hover_text("No personal settings directory available")
                .clicked()
            {
                self.message = Some(self.save());
            }
            if ui.button("Revert").clicked() {
                self.revert();
            }
            if let Some((text, failed)) = self.message {
                ui.colored_label(if failed { AXES[0] } else { GREEN }, text);
            } else if self.changed() {
                ui.colored_label(GOLD, "Unsaved. Play Log uses the saved editor.");
            }
        });
    }
}
