//! 显示当前构建阶段、引用与定位操作。
use super::theme::*;
use crate::build_ops::progress::{Job, Progress};
use eframe::egui::{self, Ui};
use xgc_host::build_progress::Stage;

impl Job {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.strong(match self.stage() {
                None => "Starting build tools…",
                Some(Stage::Prepare) => "Checking output and profile…",
                Some(Stage::Check) => "Checking project…",
                Some(Stage::Package) => "Packaging game…",
                Some(Stage::TestLaunch) => "Testing game launch…",
                Some(Stage::Publish) => "Publishing verified build…",
            });
        });
    }
}

fn label(stage: Stage) -> &'static str {
    match stage {
        Stage::Prepare => "Prepare",
        Stage::Check => "Check",
        Stage::Package => "Package",
        Stage::TestLaunch => "Test launch",
        Stage::Publish => "Publish",
    }
}

impl Progress {
    pub(super) fn status(&self, ui: &mut Ui, ok: bool) {
        if !ok {
            if let Some(stage) = self.stages.last() {
                ui.colored_label(GOLD, format!("Failed at {}", label(*stage)));
            }
        } else if self.stages.len() > 1 {
            ui.separator();
            for stage in self.stages.iter().skip(1) {
                ui.colored_label(GREEN, label(*stage));
            }
        }
    }

    pub(super) fn reference(&self, index: usize) -> Option<&xgc_host::build_progress::Reference> {
        self.audit.references.get(index)
    }

    pub(super) fn references(&mut self, ui: &mut Ui) -> Option<usize> {
        let mut locate = None;
        for (code, source) in &self.audit.issues {
            ui.label(format!("[{code}]  {source}"));
        }
        let refs = &self.audit.references;
        for (index, r) in refs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.resolved.is_none())
        {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(GOLD, format!("Missing {}", r.kind.to_ascii_lowercase()));
                ui.label(format!("{}   #{}   {}", r.document, r.entity, r.field));
                ui.label(&r.value);
                if super::locate::button(ui, r) {
                    locate = Some(index);
                }
                if ui.small_button("Copy reference").clicked() {
                    ui.ctx().copy_text(r.value.clone());
                }
            });
        }
        let count = refs.iter().filter(|r| r.resolved.is_some()).count();
        if count > 0 {
            ui.checkbox(
                &mut self.show_resolved,
                format!("Resolved references  {count}"),
            );
            if self.show_resolved {
                for (index, r) in refs.iter().enumerate() {
                    let Some(path) = &r.resolved else { continue };
                    let name = path.rsplit('/').next().unwrap_or(path);
                    let active = self.selected == Some(index);
                    let source = format!("{}   #{}   {}", r.document, r.entity, r.field);
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 24.),
                        egui::Sense::click(),
                    );
                    let response = response
                        .on_hover_text(format!("{}\n{source}\n{}\n{path}", r.kind, r.value));
                    if active || response.hovered() || response.has_focus() {
                        ui.painter().rect_filled(
                            rect,
                            2.,
                            if active || response.has_focus() {
                                BLUE.gamma_multiply(0.32)
                            } else {
                                FIELD
                            },
                        );
                    }
                    let mut row = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    row.style_mut().interaction.selectable_labels = false;
                    row.add_sized(
                        [rect.width() * 0.38, 23.],
                        egui::Label::new(egui::RichText::new(name).color(INK))
                            .truncate()
                            .halign(egui::Align::Min),
                    );
                    row.add(egui::Label::new(egui::RichText::new(&source).color(MUTED)).truncate());
                    if response.clicked() {
                        self.selected = (!active).then_some(index);
                    }
                    if active {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(MUTED, &r.kind);
                            if super::locate::button(ui, r) {
                                locate = Some(index);
                            }
                            if ui.small_button("Copy path").clicked() {
                                ui.ctx().copy_text(path.clone());
                            }
                            if ui.small_button("Copy reference").clicked() {
                                ui.ctx().copy_text(r.value.clone());
                            }
                        });
                        ui.label(path);
                        ui.label(&r.value);
                        ui.separator();
                    }
                }
            }
        }
        locate
    }
}
