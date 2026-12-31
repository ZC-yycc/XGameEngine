//! 绘制来源和严重度筛选，计数与记录由日志提供。
use super::{egui, Filter, Ui};
use crate::play_log::filter::Source;

impl Filter {
    pub(super) fn show(&mut self, ui: &mut Ui, counts: [usize; 2]) -> bool {
        let was = (self.source, self.errors);
        egui::ComboBox::from_id_salt("log-source")
            .selected_text(self.source.name())
            .width(103.)
            .show_ui(ui, |ui| {
                for src in [
                    Source::All,
                    Source::Scripts,
                    Source::Assets,
                    Source::Plugins,
                    Source::Runtime,
                ] {
                    ui.selectable_value(&mut self.source, src, src.name());
                }
            });
        for (error, label) in [(true, "Errors"), (false, "Info")] {
            let active = self.errors == Some(error);
            if ui
                .selectable_label(active, format!("{label} ({})", counts[error as usize]))
                .on_hover_text("Count before collapsing. Click the selected level to show both.")
                .clicked()
            {
                self.errors = (!active).then_some(error);
            }
        }
        was != (self.source, self.errors)
    }
}
