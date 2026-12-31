//! 工程管理窗口。只读预览独立于场景，确认离开后才切换会话。
use super::{
    project::{display_path, path_label},
    scene_prompt::line_input,
    theme::*,
    windows::Tab,
    EditorApp,
};
use crate::scene_ops::{
    form::{Browser, ProjectForm},
    project::{Action, Identity, ProjectRequest, Template},
};
use eframe::egui::{self, RichText, Ui};
use std::path::Path;

pub(super) mod directory;
mod recent;
mod templates;
pub(super) use templates::Gallery;

impl EditorApp<'_> {
    pub(super) fn request_projects(&mut self) {
        if self.can_leave_project() {
            self.open_tab(Tab::Projects);
        }
    }

    pub(super) fn show_projects(&mut self, ui: &mut Ui) {
        let mut panel = self
            .windows
            .manager
            .take()
            .unwrap_or_else(|| Box::new(ProjectForm::new(&self.recent)));
        let mut request = None;
        let mut cancel = false;
        let editable = !self.state.is_playing() && self.prompt.is_none();
        if editable {
            if let Some(path) = ui.input(|i| i.raw.dropped_files.first()?.path.clone()) {
                // 拖放只回填表单，不绕过确认，也不写入目录。
                panel.drop_path(&path);
            }
        }
        ui.add_enabled_ui(editable, |ui| {
            ui.set_width(ui.available_width());
            let wide = ui.available_width() >= 840.;
            let height = ui.available_height();
            ui.spacing_mut().item_spacing.y = 5.;
            egui::ScrollArea::vertical()
                .id_salt("projects")
                .auto_shrink([false, false])
                .max_height((height - 44.).max(52.))
                .show(ui, |ui| {
                    if wide {
                        let width = (ui.available_width() * 0.58).min(840.);
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                panel.form(ui, &mut self.windows.gallery);
                            });
                            ui.separator();
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width());
                                request = panel.recent_list(ui, &mut self.recent);
                            });
                        });
                    } else {
                        panel.form(ui, &mut self.windows.gallery);
                        ui.separator();
                        request = panel.recent_list(ui, &mut self.recent);
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                let (icon, label) = if panel.opening {
                    (Icon::Folder, "Open")
                } else {
                    (Icon::New, "Create Project")
                };
                let ready =
                    panel.browse.is_none() && panel.preview.as_ref().is_some_and(Result::is_ok);
                ui.add_enabled_ui(ready, |ui| {
                    let submit = tool(ui, icon, label, INK, ready);
                    if ui.input(|i| i.pointer.primary_pressed()) {
                        panel.pressed =
                            if ready && (submit.is_pointer_button_down_on() || submit.clicked()) {
                                panel.request()
                            } else {
                                None
                            };
                    }
                    if submit.clicked() {
                        let expected = if ui.input(|i| i.pointer.primary_released()) {
                            panel.pressed.take()
                        } else {
                            panel.request()
                        };
                        request = expected.and_then(|previous| panel.submit(previous));
                    }
                    if ui.input(|i| i.pointer.primary_released()) {
                        panel.pressed = None;
                    }
                });
                cancel = tool(ui, Icon::Close, "Cancel", MUTED, false).clicked();
                if !editable {
                    ui.colored_label(GOLD, "Stop Play or finish the current action.");
                } else if let Some(err) = &panel.error {
                    ui.add(egui::Label::new(RichText::new(err).color(AXES[0])).truncate())
                        .on_hover_text(err);
                }
            });
        });
        if cancel {
            self.windows.close(Tab::Projects);
            return;
        }
        if let Some(request) = request {
            if self.can_leave_project() {
                if self.state.is_dirty() {
                    self.confirm_switch(request);
                } else {
                    match request.open_clean(&mut self.state) {
                        Ok(()) => {
                            self.project_opened(ui.ctx(), &request);
                            return;
                        }
                        Err(err) => panel.error = Some(err),
                    }
                }
            }
        }
        self.windows.manager = Some(panel);
    }

    pub(super) fn project_opened(&mut self, ctx: &egui::Context, request: &ProjectRequest) {
        let path = &request.path;
        let replaced = match &request.action {
            Action::Open { replaced, .. } => replaced.as_deref(),
            Action::Create { .. } => None,
        };
        // 命令行授权只供启动时指定的工程使用。
        self.play_trust = Default::default();
        self.status = Some(match request.action {
            Action::Open { .. } => format!("Opened project  {}", display_path(path)),
            Action::Create { .. } => format!(
                "Created {}   ·   Ctrl+P to play",
                self.state.current_scene().unwrap_or_default()
            ),
        });
        self.project_changed(ctx, replaced);
    }
}

impl ProjectForm {
    fn fields(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if tool(ui, Icon::New, "New Project", BLUE, !self.opening).clicked() && self.opening {
                self.mode(false, None);
            }
            if tool(ui, Icon::Folder, "Open Project", BLUE, self.opening).clicked()
                && (!self.opening || self.replaced.is_some())
            {
                self.mode(true, None);
            }
        });
        if let Some(old) = &self.replaced {
            ui.colored_label(GOLD, "Locate Missing Project");
            let path = display_path(old);
            path_label(ui, &path, self.recent.paths(), None, INK).on_hover_text(path);
        }
        if let Some(browser) = &mut self.browse {
            match browser.show(ui, self.opening) {
                directory::Pick::Stay => {}
                directory::Pick::Cancel => self.browse = None,
                directory::Pick::Select(path) => self.set_path(display_path(&path)),
            }
            return;
        }
        let before = (self.path.clone(), self.first.clone());
        ui.label(if self.opening {
            "Project folder or project.xgc"
        } else {
            "Project folder  ·  Absolute path or drop an empty folder"
        });
        ui.horizontal(|ui| {
            ui.allocate_ui(egui::vec2(ui.available_width() - 100., 26.), |ui| {
                line_input(
                    ui,
                    &mut self.path,
                    r"D:\Games\MyGame",
                    std::mem::take(&mut self.focus),
                );
            });
            if tool(ui, Icon::Folder, "Browse", GOLD, false).clicked() {
                self.browse = Some(Browser::new(Path::new(&self.path)));
            }
        });
        if !self.opening {
            if before.0 != self.path {
                self.invalid_name = None;
            }
            ui.columns(2, |cols| {
                cols[0].label("Project name");
                let start = self.name_start();
                let mut name = self
                    .invalid_name
                    .clone()
                    .unwrap_or_else(|| self.path[start..].to_string());
                line_input(&mut cols[0], &mut name, "Folder name", false);
                if name != self.invalid_name.as_deref().unwrap_or(&self.path[start..]) {
                    self.set_name(name);
                }
                cols[1].label("First scene");
                line_input(&mut cols[1], &mut self.first, "Main", false);
            });
        }
        if self.preview.is_none() || before.0 != self.path || before.1 != self.first {
            self.refresh();
        }
        ui.horizontal(|ui| {
            if tool(ui, Icon::Refresh, "Recheck", BLUE, false).clicked() {
                self.refresh();
            }
            if let Some(Ok((_, scene))) = &self.preview {
                ui.colored_label(
                    GREEN,
                    if self.opening {
                        "Open in place"
                    } else {
                        "First scene"
                    },
                );
                if let Some(identity) = &self.opening_target {
                    identity.label(ui);
                }
                if !scene.is_empty() {
                    ui.add(egui::Label::new(scene).truncate())
                        .on_hover_text(scene);
                }
            }
        });
        match &self.preview {
            Some(Ok((path, _))) => {
                ui.horizontal_top(|ui| {
                    ui.colored_label(
                        MUTED,
                        if self.opening {
                            "Destination"
                        } else {
                            "Final folder"
                        },
                    );
                    ui.add(egui::Label::new(display_path(path)).wrap().selectable(true));
                });
            }
            Some(Err(message)) => {
                ui.colored_label(if self.path.is_empty() { MUTED } else { AXES[0] }, *message);
            }
            None => {}
        }
    }
}
