//! 编辑器只传递已保存工程与本次显式启动授权。命令行是唯一的导出实现。
use super::{project::path_label, scene_prompt::line_input, theme::*, windows::Tab, EditorApp};
use eframe::egui::{self, RichText};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::thread::{self, JoinHandle};

#[derive(Default)]
pub(super) struct Export {
    path: String,
    focus: bool,
    job: Option<JoinHandle<Result<String, String>>>,
    result: Option<Result<String, String>>,
}

impl Export {
    pub(super) fn running(&self) -> bool {
        self.job.is_some()
    }
}

impl EditorApp<'_> {
    pub(super) fn request_export(&mut self) {
        self.windows.export.get_or_insert_with(|| Export {
            focus: true,
            ..Default::default()
        });
        self.open_tab(Tab::Build);
    }

    fn export_command(&self, output: &str) -> Result<Command, String> {
        if self.state.is_playing() || self.state.is_dirty() {
            return Err("Stop Play and save the scene first".into());
        }
        if let Some((_, message)) = self.windows.pending_change() {
            return Err(message.into());
        }
        let session = self.state.project.as_ref().ok_or("Open a project first")?;
        let cli = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("xgc.exe");
        if !cli.is_file() {
            return Err("xgc.exe is missing. Build xgc-cli with the editor.".into());
        }
        let mut cmd = Command::new(cli);
        cmd.creation_flags(0x08000000)
            .arg("export-game")
            .arg(session.root());
        if !output.is_empty() {
            if !Path::new(output).is_absolute() {
                return Err("Use an absolute output path or leave it blank".into());
            }
            cmd.arg(output);
        }
        // 先逐对验证启动者已授权的完整集合，不能把打开陌生工程等同于执行许可。
        let plugins = &session.manifest().native_plugins;
        self.play_trust.check(plugins)?;
        for plugin in plugins {
            cmd.arg("--trust-native-plugin").arg(format!(
                "{}:{}",
                plugin.library_sha256, plugin.metadata_sha256
            ));
        }
        Ok(cmd)
    }

    // 任务生命周期与页签分开。即使切到其他窗口或全屏，完成后仍能解除写保护。
    pub(super) fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(panel) = &mut self.windows.export else {
            return;
        };
        if panel.job.as_ref().is_some_and(|job| job.is_finished()) {
            panel.result = Some(
                panel
                    .job
                    .take()
                    .unwrap()
                    .join()
                    .unwrap_or_else(|_| Err("Export interrupted".into())),
            );
        }
        if panel.running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    pub(super) fn show_export(&mut self, ui: &mut egui::Ui) {
        let Some(mut panel) = self.windows.export.take() else {
            return;
        };
        let busy = panel.running();
        let pending = self.windows.pending_change();
        let mut close = false;
        let mut scenes = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    icon(ui, Icon::Cube, BLUE);
                    ui.strong("Export Windows Game")
                        .on_hover_text("Unsigned 64-bit build. Tests launch after export.");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        scenes = ui.button("Open Scene List").clicked();
                    });
                });
                if let Some(loc) = &self.location {
                    path_label(ui, &loc.path, self.recent.roots(), None, INK)
                        .on_hover_text(&loc.path);
                }
                if let Some(p) = &self.state.project {
                    let catalog = &p.manifest().scene_catalog;
                    ui.horizontal(|ui| {
                        ui.colored_label(MUTED, "Startup");
                        ui.add(egui::Label::new(&catalog.entry_scene).truncate())
                            .on_hover_text(&catalog.entry_scene);
                        ui.separator();
                        let order = &catalog.build_order;
                        ui.label(format!("Build order  {}", order.len()))
                            .on_hover_ui(|ui| {
                                for (i, scene) in order.iter().enumerate() {
                                    ui.label(format!("{i}  {scene}"));
                                }
                            });
                    });
                }
                ui.label("Output folder");
                ui.add_enabled_ui(!busy, |ui| {
                    line_input(
                        ui,
                        &mut panel.path,
                        "Absolute path or use export.windows.json",
                        std::mem::take(&mut panel.focus),
                    );
                });
                if let Some((_, message)) = pending {
                    ui.colored_label(GOLD, message);
                } else if self.state.is_playing() {
                    ui.colored_label(GOLD, "Stop Play first");
                } else if self.state.is_dirty() {
                    ui.colored_label(GOLD, "Save the current scene first");
                }
                if busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking, packaging and testing launch...");
                    });
                }
                if let Some(result) = &panel.result {
                    let (color, text) = match result {
                        Ok(s) => (GREEN, s),
                        Err(s) => (GOLD, s),
                    };
                    ui.add(
                        egui::Label::new(RichText::new(text).color(color))
                            .wrap()
                            .selectable(true),
                    );
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !busy
                                && pending.is_none()
                                && !self.state.is_playing()
                                && !self.state.is_dirty(),
                            egui::Button::new("Export"),
                        )
                        .clicked()
                    {
                        match self.export_command(panel.path.trim()) {
                            Ok(mut cmd) => {
                                panel.result = None;
                                panel.job = Some(thread::spawn(move || {
                                    let output = cmd
                                        .output()
                                        .map_err(|e| format!("Could not start export. {e}"))?;
                                    let stdout = String::from_utf8_lossy(&output.stdout);
                                    if output.status.success() {
                                        let path = stdout
                                            .lines()
                                            .rev()
                                            .find_map(|l| l.strip_prefix("export-game: "))
                                            .ok_or("No output path returned")?;
                                        let mut summary = format!("Launch verified\n{path}");
                                        let mut warnings = stdout.lines().filter_map(|line| {
                                            line.strip_prefix("  warning: [text.system_font] ")
                                        });
                                        if let Some(first) = warnings.next() {
                                            let count = warnings.count() + 1;
                                            summary.push_str(&format!(
                                                "\nFont warnings ({count} characters)\n{first}"
                                            ));
                                        }
                                        Ok(summary)
                                    } else {
                                        Err(format!(
                                            "{}\n{stdout}",
                                            String::from_utf8_lossy(&output.stderr)
                                        ))
                                    }
                                }));
                                ui.ctx().request_repaint();
                            }
                            Err(e) => panel.result = Some(Err(e)),
                        }
                    }
                    if panel.result.is_none() {
                        close = ui.add_enabled(!busy, egui::Button::new("Cancel")).clicked();
                    }
                });
            });
        if close {
            self.windows.close(Tab::Build);
        } else {
            self.windows.export = Some(panel);
            if scenes {
                self.request_scene_manager();
            }
        }
    }
}
