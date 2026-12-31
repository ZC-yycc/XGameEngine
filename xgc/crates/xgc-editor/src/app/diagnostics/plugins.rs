//! 拒载时保留原记录。用户主动复核只更新磁盘状态，不改变运行授权。
use super::{EditorApp, Issue, Ui, BLUE, GOLD, GREEN, MUTED};
use crate::play_log::plugins::review::Review;
use eframe::egui;

#[derive(PartialEq, Eq, Clone, Copy, Hash)]
enum Page {
    Files,
    Imports,
    Steps,
}

pub(super) struct Panel {
    review: Review,
    page: Page,
}

impl Panel {
    pub(super) fn new(app: &EditorApp<'_>, issue: Issue) -> Self {
        Self {
            review: Review::new(&app.state, app.play_trust, issue),
            page: Page::Files,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, app: &mut EditorApp<'_>) -> bool {
        if !self.review.current(&app.state) {
            return true;
        }
        let mut back = false;
        ui.horizontal_wrapped(|ui| {
            back = ui.button("Back to Log").clicked();
            if ui.button("Copy Report").clicked() {
                ui.ctx().copy_text(self.review.report());
            }
            if !self.review.items.is_empty()
                && ui
                    .button("Verify Again")
                    .on_hover_text(
                        "Check the manifest and files again without loading any libraries",
                    )
                    .clicked()
            {
                self.review.verify(&app.state);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (page, title) in [
                (Page::Files, "Files"),
                (Page::Imports, "Imports"),
                (Page::Steps, "Steps"),
            ] {
                ui.selectable_value(&mut self.page, page, title);
            }
            if self.review.items.len() > 1 {
                egui::ComboBox::from_id_salt("plugin-source")
                    .selected_text(format!(
                        "{} / {}",
                        self.review.index + 1,
                        self.review.items.len()
                    ))
                    .show_ui(ui, |ui| {
                        for (n, item) in self.review.items.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.review.index,
                                n,
                                format!("{}   {}", n + 1, item.name),
                            );
                        }
                    });
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(("plugin-check", self.page, self.review.index))
            .auto_shrink([false, false])
            .show(ui, |ui| self.content(ui, app));
        back
    }

    fn content(&self, ui: &mut Ui, app: &mut EditorApp<'_>) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        let item = self.review.items.get(self.review.index);
        ui.horizontal_wrapped(|ui| {
            ui.strong(item.map_or("Native Plugin Trust", |item| &item.name));
            ui.colored_label(GOLD, &self.review.issue.message);
        });
        if let Err(reason) = &self.review.checked {
            ui.colored_label(GOLD, reason);
        }
        match (self.page, item) {
            (Page::Steps, _) => {
                ui.label("1. Confirm both SHA-256 values directly with the publisher.");
                ui.label("2. Check direct, delayed and runtime dependencies.");
                ui.label("3. Restart with one verified pair per plugin.");
                ui.monospace("--trust-native-plugin DLL_SHA256:METADATA_SHA256");
                if let Some(location) = &app.location {
                    if ui.button("Open Project Folder").clicked() && location.reveal().is_err() {
                        app.status = Some("Could not open the project folder".into());
                    }
                }
            }
            (_, None) => {
                ui.label("No plugins declared. Remove unused grants and restart.");
            }
            (Page::Files, Some(item)) => {
                ui.horizontal_wrapped(|ui| {
                    if self.review.checked.is_ok() {
                        ui.colored_label(GREEN, "Plugin files match");
                    }
                    if item.grant != self.review.issue.message {
                        ui.label(item.grant);
                    }
                });
                for (title, path) in [("Library", &item.library), ("Descriptor", &item.descriptor)]
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(MUTED, title);
                        ui.add(
                            egui::Label::new(egui::RichText::new(path).color(BLUE))
                                .selectable(true)
                                .wrap(),
                        );
                    });
                }
                ui.separator();
                ui.colored_label(MUTED, "Project folder");
                ui.label(&self.review.project);
                ui.colored_label(MUTED, "Declared SHA-256   Library");
                ui.monospace(&item.library_digest);
                ui.colored_label(MUTED, "Declared SHA-256   Descriptor");
                ui.monospace(&item.descriptor_digest);
            }
            (Page::Imports, Some(item)) => {
                ui.colored_label(MUTED, "Direct imports from the verified file");
                ui.add(egui::Label::new(&item.imports).selectable(true).wrap());
                ui.separator();
                ui.label("Delayed, indirect and runtime dependencies need separate review. No libraries were loaded for this check.");
            }
        }
    }
}
