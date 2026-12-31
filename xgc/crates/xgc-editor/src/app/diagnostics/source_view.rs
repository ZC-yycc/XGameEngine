//! 从报错行展开只读源码，保留日志列表的位置和筛选。
use crate::{
    app::{resource_picker::source, theme::*, EditorApp},
    play_log::source::SourceView,
};
use eframe::egui::{self, RichText, Ui};

impl SourceView {
    pub(in crate::app) fn show(&mut self, ui: &mut Ui, app: &mut EditorApp<'_>) -> bool {
        let mut close = false;
        let differs = self.differs();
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
                match self.location(&app.state) {
                    Ok(location) => ui.ctx().copy_text(location),
                    Err(message) => self.message = Some((message, true)),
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
                    self.message = Some(match self.launch(&app.state, &app.script_editor) {
                        Ok(()) => ("Editor started", false),
                        Err(message) => (message, true),
                    });
                }
            } else if tool(ui, Icon::Code, "Set Editor", BLUE, false).clicked() {
                app.configure_script_editor();
            }
            if tool(ui, Icon::Refresh, "Refresh", BLUE, false).clicked() {
                self.refresh(&app.state);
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
