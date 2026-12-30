//! 拒载时保留原记录。用户主动复核只更新磁盘状态，不改变运行授权。
pub(super) mod imports;
use super::{EditorApp, Issue, Ui, BLUE, GOLD, GREEN, MUTED};
use crate::play_log::plugins::{file_failure, plugin_name};
use eframe::egui;
use std::fmt::Write;

#[derive(PartialEq, Eq, Clone, Copy, Hash)]
enum Page {
    Files,
    Imports,
    Steps,
}

struct Item {
    name: String,
    grant: &'static str,
    declaration: xgc_store::NativePluginDeclaration,
    imports: Option<imports::Inspection>,
}

pub(super) struct Review {
    issue: Issue,
    project: String,
    checked: Result<(), String>,
    items: Vec<Item>,
    index: usize,
    page: Page,
}

impl Review {
    pub(super) fn new(app: &EditorApp<'_>, issue: Issue) -> Self {
        let mut review = Self {
            issue,
            project: String::new(),
            checked: Ok(()),
            items: vec![],
            index: 0,
            page: Page::Files,
        };
        let Some(project) = app.state.project.as_ref() else {
            return review;
        };
        review.project = crate::app::project::display_path(project.root());
        let declarations = &project.manifest().native_plugins;
        let report = app.play_trust.review(declarations);
        if let Ok(report) = &report {
            review.index = report.missing.first().copied().unwrap_or(0);
        }
        for (index, d) in declarations.iter().enumerate() {
            let grant = match &report {
                Err(_) => "Invalid declaration",
                Ok(r) if r.missing.contains(&index) => "Missing startup grant",
                Ok(_) => "Grant pair matched",
            };
            review.items.push(Item {
                name: plugin_name(project, index).to_owned(),
                grant,
                declaration: d.clone(),
                imports: None,
            });
        }
        review.verify(app);
        review
    }

    // 诊断记录属于拒载时的声明。列表缩短时 zip 不能把空结果算作原先的文件匹配。
    fn same_catalog(&self, app: &EditorApp<'_>) -> bool {
        app.state.project.as_ref().is_some_and(|project| {
            self.project == crate::app::project::display_path(project.root())
                && self
                    .items
                    .iter()
                    .map(|i| &i.declaration)
                    .eq(project.manifest().native_plugins.iter())
        })
    }

    fn verify(&mut self, app: &EditorApp<'_>) {
        // 整组重验失败时，不能继续展示上次核对过的导入名。
        for item in &mut self.items {
            item.imports = None;
        }
        if !self.same_catalog(app) {
            self.checked = Err(
                "Plugin declarations changed. This report belongs to the previous catalog.".into(),
            );
            return;
        }
        let Some(project) = app.state.project.as_ref() else {
            return;
        };
        self.checked = project
            .native_plugin_files()
            .map(|mut files| {
                for (item, file) in self.items.iter_mut().zip(&mut files) {
                    item.imports = Some(imports::Inspection::read(file));
                }
            })
            .map_err(|err| file_failure(project, &err.to_string()));
    }

    fn report(&self) -> String {
        let mut text = format!(
            "Native plugin   {}   Step 0\n{}\n{}\n{}\n",
            self.issue.scene,
            self.issue.message,
            self.project,
            self.checked
                .as_ref()
                .err()
                .map_or("Plugin files match", String::as_str)
        );
        for item in &self.items {
            let _ = writeln!(text, "{}   {}", item.name, item.grant);
            let _ = writeln!(
                text,
                "Library   {}\nSHA-256   {}",
                item.declaration.library, item.declaration.library_sha256
            );
            let _ = writeln!(
                text,
                "Descriptor   {}\nSHA-256   {}",
                item.declaration.metadata, item.declaration.metadata_sha256
            );
            if let Some(host) = &item.imports {
                let _ = writeln!(text, "Direct imports   {}", host.summary());
            } else {
                text.push_str("Direct imports unavailable\n");
            }
        }
        text
    }

    pub(super) fn show(&mut self, ui: &mut Ui, app: &mut EditorApp<'_>) -> bool {
        if self.checked.is_ok() && !self.same_catalog(app) {
            self.verify(app);
        }
        let mut back = false;
        ui.horizontal_wrapped(|ui| {
            back = ui.button("Back to Log").clicked();
            if ui.button("Copy Report").clicked() {
                ui.ctx().copy_text(self.report());
            }
            if !self.items.is_empty()
                && ui
                    .button("Verify Again")
                    .on_hover_text(
                        "Check the manifest and files again without loading any libraries",
                    )
                    .clicked()
            {
                self.verify(app);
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
            if self.items.len() > 1 {
                egui::ComboBox::from_id_salt("plugin-source")
                    .selected_text(format!("{} / {}", self.index + 1, self.items.len()))
                    .show_ui(ui, |ui| {
                        for (n, item) in self.items.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.index,
                                n,
                                format!("{}   {}", n + 1, item.name),
                            );
                        }
                    });
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(("plugin-check", self.page, self.index))
            .auto_shrink([false, false])
            .show(ui, |ui| self.content(ui, app));
        back
    }

    fn content(&self, ui: &mut Ui, app: &mut EditorApp<'_>) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        let item = self.items.get(self.index);
        ui.horizontal_wrapped(|ui| {
            ui.strong(item.map_or("Native Plugin Trust", |item| &item.name));
            ui.colored_label(GOLD, &self.issue.message);
        });
        if let Err(reason) = &self.checked {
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
                    if self.checked.is_ok() {
                        ui.colored_label(GREEN, "Plugin files match");
                    }
                    if item.grant != self.issue.message {
                        ui.label(item.grant);
                    }
                });
                for (title, path) in [
                    ("Library", &item.declaration.library),
                    ("Descriptor", &item.declaration.metadata),
                ] {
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
                ui.label(&self.project);
                ui.colored_label(MUTED, "Declared SHA-256   Library");
                ui.monospace(&item.declaration.library_sha256);
                ui.colored_label(MUTED, "Declared SHA-256   Descriptor");
                ui.monospace(&item.declaration.metadata_sha256);
            }
            (Page::Imports, Some(item)) => {
                ui.colored_label(MUTED, "Direct imports from the verified file");
                if let Some(host) = &item.imports {
                    host.show(ui);
                } else {
                    ui.label("Direct imports unavailable");
                }
            }
        }
    }
}
