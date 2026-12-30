//! 只复用同目录 CLI 的检查和导出。后台负责等待子进程，切页或隐藏窗口不能丢掉结果。
use super::{
    progress::{Job, Progress},
    theme::*,
    EditorApp, Export,
};
use eframe::egui::{self, Ui};
use std::{
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Output},
};
use xgc_asset::game::{BuildChange, BuildReport};

pub(super) enum Action {
    Check,
    Build,
}

pub(super) struct Outcome {
    ok: bool,
    title: &'static str,
    log: String,
    lines: Vec<String>,
    path: Option<String>,
    report: Option<BuildReport>,
    changes: bool,
    progress: Progress,
}

impl EditorApp<'_> {
    pub(in crate::app) fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(panel) = &mut self.windows.export else {
            return;
        };
        if panel
            .job
            .as_ref()
            .is_some_and(|job| job.worker.is_finished())
        {
            match panel.job.take().unwrap().worker.join() {
                Ok(Ok(result)) => {
                    // 只有实际发布成功才消费本次路径。体检与失败重试继续保留输入。
                    if result.ok && result.path.is_some() {
                        panel.path.clear();
                    }
                    panel.result = Some(result);
                }
                Ok(Err(message)) => panel.message = Some(message),
                Err(_) => panel.message = Some("Build interrupted.".into()),
            }
        }
        if panel.running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    pub(super) fn start_build_task(
        &self,
        panel: &mut Export,
        action: Action,
    ) -> Result<(), String> {
        if self.state.is_playing()
            || self.state.is_dirty()
            || panel.draft.is_some()
            || panel.running()
        {
            return Err("Stop Play and save your work first.".into());
        }
        if let Some((_, message)) = self.windows.pending_change() {
            return Err(message.into());
        }
        let session = self.state.project.as_ref().ok_or("Open a project first.")?;
        let document = panel.document.as_ref().ok_or(super::profile::INVALID)?;
        if !document
            .matches_disk(session)
            .map_err(|_| "Project changed on disk. Reopen it before exporting.")?
        {
            return Err("Profile changed on disk. Reload before exporting.".into());
        }
        let exe = std::env::current_exe().map_err(|_| "Cannot locate the editor.")?;
        #[cfg(test)]
        let exe = std::env::var_os("XGC_PLAYER")
            .map(std::path::PathBuf::from)
            .unwrap_or(exe);
        let cli = exe.with_file_name("xgc.exe");
        if !cli.is_file() {
            return Err("xgc.exe is missing. Build xgc-cli with the editor.".into());
        }
        let mut cmd = Command::new(cli);
        cmd.creation_flags(0x08000000);
        match action {
            Action::Check => {
                cmd.arg("check").arg(session.root()).arg("--editor-report");
            }
            Action::Build => {
                cmd.arg("export-game").arg(session.root());
                let output = panel.path.trim();
                if !output.is_empty() {
                    if !Path::new(output).is_absolute() {
                        return Err("Use an absolute output path or leave it blank.".into());
                    }
                    cmd.arg(output);
                }
                cmd.arg("--expect-settings").arg(document.revision(session));
                // 授权只取编辑器启动者明确提供的集合。体检无需执行这些插件。
                let plugins = &session.manifest().native_plugins;
                self.play_trust.check(plugins).map_err(|_| {
                    "Native plugin permission required. Reopen with verified grants."
                })?;
                for plugin in plugins {
                    cmd.arg("--trust-native-plugin").arg(format!(
                        "{}:{}",
                        plugin.library_sha256, plugin.metadata_sha256
                    ));
                }
            }
        }
        panel.job = Some(Job::new(cmd, action));
        Ok(())
    }
}

impl Outcome {
    pub(super) fn read(output: Output, action: Action, progress: Progress) -> Result<Self, String> {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let ok = output.status.success();
        let title = match (ok, &action) {
            (true, Action::Check) => "Project check passed",
            (false, Action::Check) => "Project check failed",
            (true, Action::Build) => "Launch verified",
            (false, Action::Build) => "Export failed",
        };
        let mut lines = Vec::new();
        let mut path = None;
        let mut report = None;
        let mut warnings = 0;
        for line in stdout.lines() {
            if let Some(data) = line
                .strip_prefix("export-report: ")
                .filter(|_| ok && matches!(action, Action::Build))
            {
                report = serde_json::from_str(data).ok();
            } else if let Some(file) = line
                .strip_prefix("export-game: ")
                .filter(|_| ok && matches!(action, Action::Build))
            {
                path = Some(file.to_owned());
            } else if let Some(summary) = line.strip_prefix("check: project=") {
                if let Some((_, counts)) = summary.rsplit_once(" scenes=") {
                    let counts = format!("scenes={counts}");
                    let values: Vec<_> = counts
                        .split_whitespace()
                        .filter_map(|field| {
                            let (name, raw) = field.split_once('=')?;
                            let value = raw.parse::<usize>().ok()?;
                            let mut field = name.to_string();
                            field.get_mut(..1)?.make_ascii_uppercase();
                            Some(format!("{field}  {value}"))
                        })
                        .collect();
                    lines.push(values.join("    "));
                }
            } else if line.starts_with("  warning: [text.system_font] ") {
                warnings += 1;
            }
        }
        if ok && !progress.completed(&action) {
            return Err(
                "Incomplete build progress. Check the CLI version and output before retrying."
                    .into(),
            );
        }
        if ok && matches!(action, Action::Build) && (path.is_none() || report.is_none()) {
            return Err(
                "Missing build report. Check the output and CLI version before retrying.".into(),
            );
        }
        if warnings != 0 {
            lines.push(format!(
                "System font required for {warnings} characters. Test on the target machine."
            ));
        }
        if !ok {
            let hint = if stderr.contains("settings.changed") {
                "Settings changed. Reload the profile or reopen the project."
            } else if lines.is_empty() {
                "Check the output folder, template and project files. Copy the log for details."
            } else {
                "Fix the reported files, then retry. Copy the log for details."
            };
            lines.insert(0, hint.into());
        }
        Ok(Self {
            ok,
            title,
            log: format!("{stdout}\n{stderr}"),
            lines,
            path,
            report,
            changes: false,
            progress,
        })
    }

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
