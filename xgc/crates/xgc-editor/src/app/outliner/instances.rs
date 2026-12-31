//! 展示来源路径与实例覆盖。差异和失败原因由预制体模块提供。
use crate::{app::theme::*, prefab_ops::instances::Description};
use eframe::egui;

impl Description<'_> {
    pub fn marker(&self) -> Option<(Icon, egui::Color32)> {
        if self.error.is_some() {
            Some((Icon::Warning, GOLD))
        } else if self.children || !self.fields.is_empty() {
            Some((Icon::Edit, BLUE))
        } else {
            None
        }
    }

    pub fn show(&self, ui: &mut egui::Ui, hover: bool) {
        ui.set_max_width(if hover { 310. } else { 224. });
        if let Some(root) = self.root {
            ui.colored_label(MUTED, format!("Instance root #{root}"));
        }
        if let Some(path) = self.path {
            ui.add(egui::Label::new(path).wrap());
        }
        if let Some((label, error)) = self.error {
            ui.colored_label(GOLD, label);
            if hover {
                ui.add(egui::Label::new(error).wrap());
            }
        }
        if self.children {
            ui.label("Child overrides");
        }
        if !self.fields.is_empty() {
            ui.colored_label(MUTED, format!("Overrides  {}", self.fields.len()));
            for field in self.fields.iter().take(3) {
                ui.add(egui::Label::new(field).wrap());
            }
        }
    }
}
