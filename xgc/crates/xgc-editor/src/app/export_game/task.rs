//! 只复用同目录 CLI 的检查和导出。后台负责等待子进程，切页或隐藏窗口不能丢掉结果。
use super::{theme::*, EditorApp};
use crate::build_ops::Outcome;
use eframe::egui::{self, Ui};
use xgc_asset::game::BuildChange;

impl EditorApp<'_> {
    pub(in crate::app) fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(panel) = &mut self.windows.export else {
            return;
        };
        panel.poll();
        if panel.running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

impl Outcome {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
    ) -> (bool, Option<&xgc_host::build_progress::Reference>) {
        let mut locate = None;
        let mut back = false;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(if self.ok { GREEN } else { GOLD }, self.title);
            if ui.button("Copy Log").clicked() {
                ui.ctx().copy_text(self.log.clone());
            }
            if let Some(path) = &self.path {
                if ui.button("Copy Path").clicked() {
                    ui.ctx().copy_text(path.clone());
                }
            }
            back = ui.button("Profile").clicked();
            self.progress.status(ui, self.ok);
        });
        egui::ScrollArea::vertical()
            .id_salt("build-report")
            .show(ui, |ui| {
                locate = self.progress.references(ui);
                if let Some(path) = &self.path {
                    ui.add(egui::Label::new(path).truncate())
                        .on_hover_text(path);
                }
                for line in &self.lines {
                    ui.label(line);
                }
                if let Some(report) = &self.report {
                    ui.horizontal_wrapped(|ui| {
                        if report.previous.is_some() {
                            ui.checkbox(&mut self.changes, "Changes only");
                        }
                        ui.label(format!("Startup   {}", report.entry));
                    });
                    ui.add(egui::Label::new(format!("Package   {}", report.package)).truncate())
                        .on_hover_text(&report.package);
                    if let Some(previous) = &report.previous {
                        ui.add(egui::Label::new(format!("Previous   {previous}")).truncate())
                            .on_hover_text(previous);
                    }
                    for item in &report.items {
                        if self.changes && item.change == BuildChange::Unchanged {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            let color = match item.change {
                                BuildChange::Added => GREEN,
                                BuildChange::Changed => BLUE,
                                BuildChange::Removed => GOLD,
                                BuildChange::Unchanged => MUTED,
                            };
                            ui.colored_label(color, format!("{:?}", item.change));
                            ui.monospace(format!("{} B", item.size));
                            ui.add(egui::Label::new(&item.path).truncate())
                                .on_hover_text(&item.path);
                        });
                    }
                }
            });
        (
            back,
            locate.and_then(|index| self.progress.reference(index)),
        )
    }
}
