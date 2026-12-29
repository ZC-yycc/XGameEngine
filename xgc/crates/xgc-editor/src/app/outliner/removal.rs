//! 列出完整分支再确认。取消或切换选择都不会向世界提交命令。
use super::{egui, EditorApp, GOLD, MUTED};

impl EditorApp<'_> {
    pub(in crate::app) fn request_removal(&mut self) -> Result<String, String> {
        let review = self.state.review_removal()?;
        if review.entries.len() == 1 {
            self.state.apply_removal(&review)?;
            return Ok("Deleted".into());
        }
        self.tree.removal = Some(review);
        self.show_tree();
        Ok("Review deletion in Hierarchy".into())
    }

    pub(in crate::app) fn cancel_removal(&mut self) -> bool {
        if self.tree.removal.take().is_some() {
            self.status = Some("Deletion canceled".into());
            return true;
        }
        false
    }

    pub(super) fn removal_review(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(review) = self.tree.removal.take() else {
            return false;
        };
        if !review.current(&self.state) || self.pending_name() {
            self.status = Some("Deletion canceled. Selection or scene changed.".into());
            ui.ctx().request_repaint();
            return false;
        }
        let count = review.entries.len();
        ui.colored_label(GOLD, format!("Delete {count} objects?"));
        let mut submit = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            submit = ui
                .add_enabled(
                    !self.windows.exporting() && self.prompt.is_none(),
                    egui::Button::new(egui::RichText::new("Delete Branch").color(GOLD)),
                )
                .clicked();
            cancel = ui.button("Cancel").on_hover_text("Esc").clicked();
        });
        ui.colored_label(MUTED, "All descendants included");
        let height = ui.text_style_height(&egui::TextStyle::Body);
        egui::ScrollArea::vertical()
            .id_salt(("branch-review", review.entries[0].0))
            // 短名称不能缩小滚轮命中区域，虚拟滚动使用标签实际行高。
            .auto_shrink([false, true])
            .show_rows(ui, height, count, |ui, rows| {
                for (id, name) in &review.entries[rows] {
                    let label = format!("#{id}  {name}");
                    ui.add(egui::Label::new(&label).truncate())
                        .on_hover_text(label);
                }
            });
        if submit {
            self.status = Some(match self.state.apply_removal(&review) {
                Ok(()) => format!("Deleted {count} objects"),
                Err(message) => message,
            });
        } else if cancel {
            self.status = Some("Deletion canceled".into());
        } else {
            self.tree.removal = Some(review);
            return true;
        }
        ui.ctx().request_repaint();
        true
    }
}
