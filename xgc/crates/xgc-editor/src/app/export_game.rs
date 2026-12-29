//! 编辑器只传递已保存工程与本次显式启动授权。命令行是唯一的导出实现。
use super::{
    project::path_label,
    scene_prompt::{line_input, Prompt},
    theme::*,
    EditorApp,
};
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
        self.prompt = Some(Prompt::Export(Box::new(Export {
            focus: true,
            ..Default::default()
        })));
    }

    fn export_command(&self, output: &str) -> Result<Command, String> {
        if self.state.is_playing() || self.state.is_dirty() {
            return Err("Stop Play and save the scene first".into());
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

    pub(super) fn show_export(&mut self, ctx: &egui::Context, mut panel: Box<Export>) {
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
        let busy = panel.running();
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let mut close = false;
        let dialog = egui::Modal::new(egui::Id::new("export-game"))
            .backdrop_color(egui::Color32::from_black_alpha(145))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| {
                ui.set_width(504.);
                ui.spacing_mut().item_spacing.y = 9.;
                ui.horizontal(|ui| {
                    icon(ui, Icon::Cube, BLUE);
                    ui.label(
                        RichText::new("Export Windows Game")
                            .size(18.)
                            .strong()
                            .color(INK),
                    );
                });
                if let Some(loc) = &self.location {
                    path_label(ui, &loc.path, self.recent.roots(), None, INK)
                        .on_hover_text(&loc.path);
                }
                ui.label("Uses saved scenes and export.windows.json. Tests the game after export.");
                ui.colored_label(
                    MUTED,
                    "Unsigned 64-bit build. Ship the entire folder and launch the executable inside.",
                );
                ui.label("Output folder");
                ui.add_enabled_ui(!busy, |ui| {
                    line_input(
                        ui,
                        &mut panel.path,
                        "Leave blank for the configured path. Default is AppName-Windows beside the project or tools.",
                        std::mem::take(&mut panel.focus),
                    );
                });
                if self.state.is_dirty() {
                    ui.colored_label(GOLD, "Save the current scene first");
                }
                if busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking, packaging and testing launch…");
                    });
                }
                if let Some(result) = &panel.result {
                    let (color, text) = match result {
                        Ok(s) => (GREEN, s),
                        Err(s) => (GOLD, s),
                    };
                    egui::ScrollArea::vertical()
                        .max_height(180.)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(text).color(color))
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !busy && !self.state.is_dirty(),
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
                                ctx.request_repaint();
                            }
                            Err(e) => panel.result = Some(Err(e)),
                        }
                    }
                    close = ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(if panel.result.is_some() {
                                "Close"
                            } else {
                                "Cancel"
                            }),
                        )
                        .clicked();
                });
            });
        if panel.running() || !(close || dialog.should_close()) {
            self.prompt = Some(Prompt::Export(panel));
        }
    }
}
