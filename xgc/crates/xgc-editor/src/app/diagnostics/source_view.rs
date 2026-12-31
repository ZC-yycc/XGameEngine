//! 保留报错行和当时的版本。只读预览可刷新，启动前重新校验路径和文件内容。
use crate::{
    app::{project::display_path, resource_picker::source, script_editor, theme::*, EditorApp},
    play_log::ScriptEvent,
    resource_ops::ScriptPreview,
};
use eframe::egui::{self, RichText, Ui};
use std::{fs, path::PathBuf};

pub(super) struct SourceView {
    path: String,
    line: Option<usize>,
    recorded: Option<String>,
    excerpt: Option<String>,
    disk: Option<(ScriptPreview, String)>,
    reveal: bool,
    message: Option<(&'static str, bool)>,
}

impl SourceView {
    pub fn new(
        app: &EditorApp<'_>,
        path: String,
        line: Option<usize>,
        event: Option<&ScriptEvent>,
    ) -> Self {
        let mut view = Self {
            path,
            line,
            recorded: event
                .and_then(|s| s.attempted.as_ref().or(s.active.as_ref()))
                .cloned(),
            excerpt: event.and_then(|s| s.line_text.clone()),
            disk: None,
            reveal: true,
            message: None,
        };
        view.refresh(app);
        view
    }

    fn file(&self, app: &EditorApp<'_>) -> Option<PathBuf> {
        let root = app.state.asset_root()?;
        xgc_asset::authoring::visible_file(root, &self.path).then(|| root.join(&self.path))
    }

    fn refresh(&mut self, app: &EditorApp<'_>) {
        self.reveal = true;
        self.message = None;
        self.disk = self.file(app).and_then(|file| {
            let script = ScriptPreview::read(&self.path, &file).ok()?;
            let digest = xgc_asset::content_digest(script.source.as_bytes());
            Some((script, digest))
        });
    }

    fn launch(&self, app: &EditorApp<'_>) -> Result<(), &'static str> {
        let file = self
            .file(app)
            .ok_or("File unavailable. Restore it and refresh.")?;
        let (script, _) = self.disk.as_ref().ok_or("Refresh before opening.")?;
        let data =
            fs::read(&file).map_err(|_| "Cannot read this script. Check access and refresh.")?;
        if data != script.source.as_bytes() {
            return Err("File changed. Refresh before opening.");
        }
        let line = self.line.filter(|n| *n <= script.lines.len());
        app.script_editor.open(&display_path(&file), line)
    }

    pub fn show(&mut self, ui: &mut Ui, app: &mut EditorApp<'_>) -> bool {
        let mut close = false;
        let differs = self
            .disk
            .as_ref()
            .zip(self.recorded.as_ref())
            .map(|((_, hash), original)| hash != original);
        ui.horizontal_wrapped(|ui| {
            icon(ui, Icon::Code, BLUE);
            ui.strong("Source on disk   Read only");
            let (color, status) = match (self.disk.is_some(), differs) {
                (false, _) => (AXES[0], "File unavailable"),
                (_, Some(true)) => (GOLD, "Disk differs"),
                (_, Some(false)) => (GREEN, "Disk matches"),
                _ => (MUTED, "Version unknown"),
            };
            ui.colored_label(color, status).on_hover_text(
                "Compared at last refresh. Edit Script checks again before opening.",
            );
            if let Some(n) = self.line {
                ui.colored_label(GOLD, format!("Recorded line {n}"))
                    .on_hover_text("Lua reports line numbers. Copy and open use column 1.");
            }
        });
        ui.add(egui::Label::new(&self.path).truncate())
            .on_hover_text(&self.path);
        if differs != Some(false) {
            if let Some((n, excerpt)) = self.line.zip(self.excerpt.as_ref()) {
                let row = format!("Recorded   {n}   {excerpt}");
                ui.add(egui::Label::new(RichText::new(&row).monospace().color(GOLD)).truncate())
                    .on_hover_text(&row);
            }
        }
        let missing_line = self
            .line
            .filter(|&n| self.disk.as_ref().is_some_and(|(s, _)| n > s.lines.len()));
        if let Some(n) = missing_line {
            ui.colored_label(AXES[0], format!("File changed. Line {n} no longer exists."));
        }
        ui.horizontal_wrapped(|ui| {
            if tool(ui, Icon::File, "Copy Location", BLUE, false)
                .on_hover_text("Copy absolute path and recorded line, starting at column 1")
                .clicked()
            {
                if let Some(root) = app.state.asset_root() {
                    let file = display_path(&root.join(&self.path));
                    match script_editor::location(&file, self.line) {
                        Ok(location) => ui.ctx().copy_text(location),
                        Err(message) => self.message = Some((message, true)),
                    }
                }
            }
            if app.script_editor.configured() {
                let label = if missing_line.is_some() {
                    "Open File"
                } else {
                    "Edit Script"
                };
                if ui
                    .add_enabled_ui(self.disk.is_some(), |ui| {
                        tool(ui, Icon::Code, label, BLUE, false)
                    })
                    .inner
                    .on_hover_text("Open the file on disk in the saved editor")
                    .clicked()
                {
                    self.message = Some(match self.launch(app) {
                        Ok(()) => ("Editor started", false),
                        Err(message) => (message, true),
                    });
                }
            } else if tool(ui, Icon::Code, "Set Editor", BLUE, false).clicked() {
                app.configure_script_editor();
            }
            if tool(ui, Icon::Refresh, "Refresh", BLUE, false).clicked() {
                self.refresh(app);
            }
            close = tool(ui, Icon::Close, "Close Source", MUTED, false).clicked();
        });
        if let Some((message, failed)) = self.message {
            ui.colored_label(if failed { AXES[0] } else { GREEN }, message);
        }
        if let Some((script, _)) = &self.disk {
            let stride = ui.text_style_height(&egui::TextStyle::Monospace).ceil() + 2.;
            let rows = ((ui.available_height() - 8.) / stride).max(1.);
            source::lines(
                ui,
                &self.path,
                script,
                self.line,
                std::mem::take(&mut self.reveal),
                rows,
            );
        } else {
            ui.colored_label(MUTED, "Restore a readable project file, then refresh.");
        }
        close
    }
}
