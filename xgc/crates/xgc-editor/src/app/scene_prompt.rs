//! 场景离开确认。窗口请求只保存意图，确认时才允许写入或放弃当前草稿。
use super::{apply_prompt::ApplyPrompt, project::display_path, theme::*, EditorApp};
use super::{
    project_manager::{ProjectManager, ProjectRequest},
    scene_manager::SceneManager,
};
use crate::{scene_ops::LeaveScene, EditorState};
use eframe::egui::{self, RichText, ViewportCommand};
use std::path::Path;

pub(super) enum Prompt {
    Preferences,
    #[cfg(windows)]
    Export(Box<super::export_game::Export>),
    Diagnostic(super::diagnostics::Detail),
    NewObject(super::outliner::NewObject),
    Component(super::component_picker::ComponentPicker),
    Resources(Box<super::resource_picker::Picker>),
    Scene(ScenePrompt),
    Apply(Box<ApplyPrompt>),
    Projects(Box<ProjectManager>),
    Scenes(Box<SceneManager>),
}

enum Destination {
    Stay,
    Scene(
        String,
        Option<(xgc_base::EntityId, crate::resource_ops::Binding)>,
    ),
    ProjectCopy,
    Switch(ProjectRequest),
    Close,
}

pub(super) struct ScenePrompt {
    destination: Destination,
    focus_path: bool,
    path: String,
    error: Option<String>,
}

enum Choice {
    Save,
    Discard,
    Cancel,
}

impl ScenePrompt {
    fn new(destination: Destination) -> Self {
        Self {
            destination,
            focus_path: true,
            path: String::new(),
            error: None,
        }
    }

    fn path_input(&mut self, ui: &mut egui::Ui, hint: &str) {
        line_input(
            ui,
            &mut self.path,
            hint,
            std::mem::take(&mut self.focus_path),
        );
    }
}

// 单行编辑器在粘贴长路径时也会向父布局申请整行宽度。隔离这一行，防止对话框和按钮跳动。
pub(super) fn line_input(ui: &mut egui::Ui, value: &mut String, hint: &str, focus: bool) -> bool {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y.max(24.));
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let response = row.add(
        egui::TextEdit::singleline(value)
            .desired_width(f32::INFINITY)
            .min_size(size)
            .hint_text(hint),
    );
    if focus {
        response.request_focus();
    }
    response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

impl ScenePrompt {
    fn show(&mut self, ctx: &egui::Context, state: &EditorState) -> Option<Choice> {
        let mut choice = None;
        let dialog = egui::Modal::new(egui::Id::new("scene-save"))
            .backdrop_color(egui::Color32::from_black_alpha(145))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| {
                ui.set_width(464.);
                ui.spacing_mut().item_spacing.y = 9.;
                let (title, save, discard) = match self.destination {
                    Destination::Stay => ("Save Scene", "Save File", None),
                    Destination::ProjectCopy => ("Save Project As", "Save and Switch", None),
                    Destination::Scene(..) | Destination::Switch(_) => {
                        ("Unsaved Changes", "Save and Open", Some("Discard and Open"))
                    }
                    Destination::Close => ("Unsaved Changes", "Save and Close", Some("Discard and Close")),
                };
                ui.horizontal(|ui| {
                    icon(ui, Icon::Layers, GOLD);
                    ui.label(RichText::new(title).size(18.).strong().color(INK));
                });
                let copying = matches!(self.destination, Destination::ProjectCopy);
                let path = if copying {
                    state
                        .project
                        .as_ref()
                        .and_then(|p| p.manifest_path().parent())
                } else {
                    state.path()
                };
                if let Some(path) = path {
                    ui.colored_label(
                        MUTED,
                        if copying {
                            "Current project"
                        } else {
                            "Current scene"
                        },
                    );
                    egui::Frame::none()
                        .fill(FIELD)
                        .inner_margin(9.)
                        .rounding(4.)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(RichText::new(display_path(path)).color(INK))
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                }
                if copying {
                    ui.label("Full path to a new folder in an existing directory");
                    self.path_input(ui, r"D:\Games\MyGame");
                    ui.label("Copies registered scenes, assets, controls and plugins. The copy starts with a new edit history.");
                    if state.is_dirty() {
                        ui.colored_label(GOLD, "Unsaved edits are saved in the new project only.");
                    }
                } else if path.is_none() {
                    ui.label("Choose a new .json path. Existing files are protected.");
                    self.path_input(ui, r"D:\MyGame\scene.json");
                }
                if let Destination::Scene(path, _) = &self.destination {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(MUTED, "Open next");
                        ui.strong(path);
                    });
                }
                if let Destination::Switch(request) = &self.destination {
                    ui.colored_label(MUTED, "Switch to project");
                    ui.add(egui::Label::new(display_path(&request.path)).wrap());
                }
                if state.is_playing() {
                    ui.colored_label(GOLD, "Save and Close stops Play and saves only edits from before Play.");
                }
                if let Some(err) = &self.error {
                    ui.add(egui::Label::new(RichText::new(err).color(AXES[0])).wrap());
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if let Some(label) = discard {
                        if tool(ui, Icon::Undo, label, GOLD, false).clicked() {
                            choice = Some(Choice::Discard);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if tool(ui, Icon::Save, save, INK, true).clicked() {
                            choice = Some(Choice::Save);
                        }
                        if tool(ui, Icon::Close, "Cancel", MUTED, false).clicked() {
                            choice = Some(Choice::Cancel);
                        }
                    });
                });
            });
        if dialog.should_close() {
            return Some(Choice::Cancel);
        }
        choice
    }
}

impl EditorApp<'_> {
    pub(super) fn confirm_switch(&mut self, request: ProjectRequest) {
        self.prompt = Some(Prompt::Scene(ScenePrompt::new(Destination::Switch(
            request,
        ))));
    }

    pub(super) fn request_project_copy(&mut self) {
        self.prompt = Some(Prompt::Scene(ScenePrompt::new(Destination::ProjectCopy)));
    }

    pub(super) fn request_first_save(&mut self) {
        self.prompt = Some(Prompt::Scene(ScenePrompt::new(Destination::Stay)));
    }

    pub(super) fn request_scene(&mut self, path: String) {
        self.request_scene_selection(path, None);
    }

    pub(super) fn request_scene_selection(
        &mut self,
        path: String,
        focus_field: Option<(xgc_base::EntityId, crate::resource_ops::Binding)>,
    ) {
        if self.state.is_dirty() && !self.state.is_playing() {
            self.prompt = Some(Prompt::Scene(ScenePrompt::new(Destination::Scene(
                path,
                focus_field,
            ))));
        } else if let Err(err) = self.switch_scene(&path, LeaveScene::RequireClean, focus_field) {
            self.status = Some(err);
        }
    }

    fn switch_scene(
        &mut self,
        path: &str,
        choice: LeaveScene,
        focus_field: Option<(xgc_base::EntityId, crate::resource_ops::Binding)>,
    ) -> Result<(), String> {
        self.state.replace_scene(path, choice)?;
        self.reset_scene_panels();
        if let Some(v) = &mut self.viewport {
            v.renderer.reset_taa_history();
        }
        self.status = Some(format!("Opened scene {path}"));
        if let Some((id, slot)) = focus_field {
            self.reveal_resource(id, slot);
        }
        Ok(())
    }

    pub(super) fn scene_prompt(&mut self, ctx: &egui::Context) {
        if self.close_confirmed {
            return;
        }
        let closing = ctx.input(|i| i.viewport().close_requested());
        #[cfg(windows)]
        if closing && matches!(&self.prompt,Some(Prompt::Export(panel)) if panel.running()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return;
        }
        if closing && !matches!(self.prompt, Some(Prompt::Scene(_))) {
            self.prompt = None;
        }
        if closing && self.state.is_dirty() {
            // eframe 收到关闭事件默认会退出。即使对话框已打开，重复请求仍须取消。
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if let Some(Prompt::Scene(prompt)) = &mut self.prompt {
                if matches!(
                    prompt.destination,
                    Destination::ProjectCopy | Destination::Switch(_)
                ) {
                    prompt.path.clear();
                    prompt.error = None;
                }
                prompt.destination = Destination::Close;
            } else {
                self.prompt = Some(Prompt::Scene(ScenePrompt::new(Destination::Close)));
            }
        }
        let mut prompt = match self.prompt.take() {
            Some(Prompt::Preferences) => return self.show_preferences(ctx),
            #[cfg(windows)]
            Some(Prompt::Export(panel)) => return self.show_export(ctx, panel),
            Some(Prompt::Scene(prompt)) => prompt,
            Some(Prompt::Apply(preview)) => return self.show_apply(ctx, preview),
            Some(Prompt::Projects(panel)) => return self.show_projects(ctx, panel),
            Some(Prompt::Scenes(panel)) => return self.show_scene_manager(ctx, panel),
            Some(Prompt::Diagnostic(detail)) => return self.show_diagnostic(ctx, detail),
            Some(Prompt::NewObject(panel)) => return self.show_new_object(ctx, panel),
            Some(Prompt::Component(panel)) => return self.show_component_picker(ctx, panel),
            Some(Prompt::Resources(panel)) => return self.show_resources(ctx, panel),
            None => return,
        };
        let Some(choice) = prompt.show(ctx, &self.state) else {
            self.prompt = Some(Prompt::Scene(prompt));
            return;
        };
        ctx.request_repaint();
        let leave = match choice {
            Choice::Cancel => return,
            Choice::Save => LeaveScene::Save,
            Choice::Discard => LeaveScene::Discard,
        };
        let result = match &prompt.destination {
            Destination::ProjectCopy => self.switch_to_copy(ctx, &prompt.path),
            Destination::Switch(request) => self.switch_project(
                ctx,
                request,
                (leave == LeaveScene::Save).then_some(prompt.path.as_str()),
            ),
            Destination::Scene(path, id) => self.switch_scene(path, leave, *id),
            Destination::Close | Destination::Stay if leave == LeaveScene::Save => {
                self.save_draft(&prompt.path)
            }
            _ => Ok(()),
        };
        if let Err(err) = result {
            prompt.error = Some(err);
            self.prompt = Some(Prompt::Scene(prompt));
        } else if matches!(prompt.destination, Destination::Close) {
            self.close_confirmed = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    pub(super) fn save_draft(&mut self, path: &str) -> Result<(), String> {
        let path = Path::new(path.trim());
        if self.state.path().is_none()
            && !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        {
            return Err("Enter a file path ending in .json".into());
        }
        if self.state.is_playing() {
            self.state.stop();
        }
        if self.state.path().is_some() {
            self.state.save()?;
        } else {
            self.state.save_as(path)?;
        }
        self.status = Some("Saved".to_owned());
        Ok(())
    }
}

impl EditorApp<'_> {
    fn show_preferences(&mut self, ctx: &egui::Context) {
        // 编辑器只有一种界面语言，不借用玩家设置，也不往工程目录写偏好文件。
        let dialog = egui::Modal::new(egui::Id::new("editor-preferences"))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(18.))
            .show(ctx, |ui| {
                ui.set_width(320.);
                ui.spacing_mut().item_spacing.y = 12.;
                ui.heading("Editor Preferences");
                ui.horizontal(|ui| {
                    let label = ui.label("Language");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("editor-language")
                            .width(164.)
                            .selected_text("English")
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(true, "English").clicked() {
                                    ui.close_menu();
                                }
                            })
                            .response
                            .labelled_by(label.id);
                    });
                });
                ui.add_space(8.);
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_sized([76., 26.], egui::Button::new("Close"))
                        .clicked()
                })
                .inner
            });
        if !dialog.inner && !dialog.should_close() {
            self.prompt = Some(Prompt::Preferences);
        }
    }
}
