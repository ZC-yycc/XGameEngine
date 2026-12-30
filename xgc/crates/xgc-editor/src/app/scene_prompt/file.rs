//! 单场景首次保存和冲突另存都只创建新文件。工作页隐藏时保留路径，关闭后不保留退出意图。
use super::{display_path, line_input, theme::*, Destination, EditorApp, ViewportCommand};
use crate::app::windows::Tab;
use eframe::egui::{self, Ui};
use std::path::Path;

pub(in crate::app) struct FileDraft {
    path: String,
    focus: bool,
    destination: Destination,
    error: Option<&'static str>,
}

impl FileDraft {
    pub(in crate::app) fn cancel_leave(&mut self) {
        self.destination = Destination::Stay;
    }

    fn show(&mut self, ui: &mut Ui, source: Option<&Path>, editable: bool) -> (bool, bool) {
        let mut save = false;
        let mut cancel = false;
        egui::ScrollArea::vertical()
            .id_salt("save-new-file")
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(790.));
                if let Some(path) = source {
                    ui.colored_label(MUTED, "Current scene");
                    ui.label(display_path(path));
                }
                ui.strong("New scene file");
                ui.label("Choose a new .json path. Existing files are protected.");
                line_input(
                    ui,
                    &mut self.path,
                    r"D:\MyGame\scene.json",
                    std::mem::take(&mut self.focus),
                );
                let label = match &self.destination {
                    Destination::Close => "Save and Close",
                    Destination::Switch(request) => {
                        ui.colored_label(MUTED, "Switch to project");
                        ui.label(display_path(&request.path));
                        "Save and Open"
                    }
                    _ => "Save File",
                };
                if let Some(error) = self.error {
                    ui.colored_label(GOLD, error);
                }
                ui.horizontal_wrapped(|ui| {
                    save = ui
                        .add_enabled_ui(editable, |ui| tool(ui, Icon::Save, label, INK, true))
                        .inner
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                    if !editable {
                        ui.colored_label(GOLD, "Stop Play before saving");
                    }
                });
            });
        (save, cancel)
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn request_first_save(&mut self) {
        self.open_file_form(Destination::Stay);
    }

    pub(super) fn open_file_form(&mut self, destination: Destination) {
        if self.state.project_root().is_some() {
            return;
        }
        let panel = self.windows.file.get_or_insert_with(|| {
            Box::new(FileDraft {
                path: String::new(),
                focus: true,
                destination: Destination::Stay,
                error: None,
            })
        });
        panel.destination = destination;
        panel.focus = true;
        self.open_tab(Tab::SaveScene);
    }

    pub(in crate::app) fn scene_file(&mut self, ui: &mut Ui) {
        let Some(mut panel) = self.windows.file.take() else {
            return;
        };
        let (save, cancel) = panel.show(ui, self.state.path(), !self.state.is_playing());
        if cancel {
            self.windows.close(Tab::SaveScene);
            return;
        }
        if save && self.prompt.is_none() && !self.state.is_playing() && self.can_leave_project() {
            let path = Path::new(panel.path.trim());
            let result = if !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json"))
                || !path.is_absolute()
            {
                Err("Enter an absolute file path ending in .json")
            } else if path.try_exists().unwrap_or(true) {
                Err("Choose a new path. The file may already exist.")
            } else if let Destination::Switch(request) = &panel.destination {
                self.switch_project(ui.ctx(), request, Some(super::SaveTarget::New(path)))
                    .map_err(|_| "Could not switch projects. Check the project and scene paths.")
            } else {
                self.state.save_as(path).map_err(|_| {
                    "Could not create the scene. Check the path and folder permissions."
                })
            };
            match result {
                Ok(()) => {
                    self.windows.close(Tab::SaveScene);
                    if matches!(panel.destination, Destination::Close) {
                        self.close_confirmed = true;
                        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                    } else if matches!(panel.destination, Destination::Stay) {
                        self.status = Some(format!("Saved  {}", display_path(path)));
                    }
                    return;
                }
                Err(error) => panel.error = Some(error),
            }
        }
        self.windows.file = Some(panel);
    }
}
