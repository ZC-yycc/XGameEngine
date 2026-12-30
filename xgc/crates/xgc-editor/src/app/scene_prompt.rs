//! 场景离开确认。窗口请求只保存意图，确认时才允许写入或放弃当前草稿。
use super::project_manager::ProjectRequest;
use super::{project::display_path, theme, theme::*, EditorApp};
use crate::{resource_ops::Usage, scene_ops::LeaveScene, EditorState};
use eframe::egui::{self, RichText, ViewportCommand};
use std::path::Path;
pub(super) mod file;
mod summary;
mod views;
use summary::Summary;
pub(super) use views::Views;

const SAVE_ERROR: &str =
    "Could not save the scene. Check for changes on disk or a read-only folder.";

pub(super) enum Prompt {
    NewObject(super::outliner::NewObject),
    Component(super::component_picker::ComponentPicker),
    Scene(ScenePrompt),
}

pub(super) enum SaveTarget<'a> {
    Current,
    New(&'a Path),
}

enum Destination {
    Stay,
    Scene(String, Option<Box<Usage>>),
    Switch(ProjectRequest),
    Close,
}

pub(super) struct ScenePrompt {
    destination: Destination,
    summary: Summary,
    error: Option<String>,
}

enum Choice {
    Review,
    Save,
    Copy,
    Discard,
    Cancel,
}

impl ScenePrompt {
    fn new(destination: Destination, state: &EditorState) -> Self {
        Self {
            destination,
            summary: Summary::collect(state),
            error: None,
        }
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
    fn show(
        &mut self,
        ctx: &egui::Context,
        state: &EditorState,
        location: Option<&super::project::Location>,
    ) -> Option<Choice> {
        let mut choice = None;
        let dialog = egui::Modal::new(egui::Id::new("scene-save"))
            .backdrop_color(egui::Color32::from_black_alpha(145))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| {
                ui.set_width(464.);
                ui.spacing_mut().item_spacing.y = 9.;
                let (title, save, discard) = match self.destination {
                    Destination::Stay => ("Save failed", "Retry Save", None),
                    Destination::Scene(..) | Destination::Switch(_) => {
                        ("Unsaved Changes", "Save and Open", Some("Discard and Open"))
                    }
                    Destination::Close => (
                        "Unsaved Changes",
                        "Save and Close",
                        Some("Discard and Close"),
                    ),
                };
                ui.horizontal(|ui| {
                    icon(ui, Icon::Layers, GOLD);
                    ui.label(RichText::new(title).size(18.).strong().color(INK));
                });
                egui::Frame::none()
                    .fill(FIELD)
                    .inner_margin(9.)
                    .rounding(4.)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 4.;
                        egui::ScrollArea::vertical()
                            .id_salt("change-review")
                            .max_height(170.)
                            .show(ui, |ui| {
                                self.summary.show(ui, state, location);
                            });
                    });
                if let Destination::Scene(path, _) = &self.destination {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(MUTED, "Open next");
                        ui.strong(path);
                    });
                }
                if let Destination::Switch(request) = &self.destination {
                    ui.colored_label(MUTED, "Switch to project");
                    let path = display_path(&request.path);
                    ui.add(egui::Label::new(&path).truncate())
                        .on_hover_text(path);
                }
                if state.is_playing() {
                    ui.colored_label(
                        GOLD,
                        "Save and Close stops Play and saves only edits from before Play.",
                    );
                }
                if let Some(err) = &self.error {
                    ui.add(egui::Label::new(RichText::new(err).color(AXES[0])).wrap());
                    if state.path().is_some() && state.is_dirty() && !state.is_playing() {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Review Changes")
                                .on_hover_text("Stay in this scene and compare the draft with the saved and disk versions")
                                .clicked()
                            {
                                choice = Some(Choice::Review);
                            }
                            if ui.button("Save a Copy").clicked() {
                                choice = Some(Choice::Copy);
                            }
                            ui.colored_label(MUTED, "Keep the original file.");
                        });
                    }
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
        self.prompt = Some(Prompt::Scene(ScenePrompt::new(
            Destination::Switch(request),
            &self.state,
        )));
    }

    pub(super) fn save_failure(&mut self) {
        let mut prompt = ScenePrompt::new(Destination::Stay, &self.state);
        prompt.error = Some(SAVE_ERROR.into());
        self.prompt = Some(Prompt::Scene(prompt));
    }

    pub(super) fn request_scene(&mut self, path: String) {
        self.request_scene_selection(path, None);
    }

    pub(super) fn request_scene_selection(
        &mut self,
        path: String,
        focus_field: Option<Box<Usage>>,
    ) {
        if self.windows.exporting()
            || !self.name_ready()
            || !self.particle_ready()
            || !self.resource_ready()
        {
            return;
        }
        if self.state.is_dirty() && !self.state.is_playing() {
            self.prompt = Some(Prompt::Scene(ScenePrompt::new(
                Destination::Scene(path, focus_field),
                &self.state,
            )));
        } else if let Err(err) =
            self.switch_scene(&path, LeaveScene::RequireClean, focus_field.as_deref())
        {
            self.status = Some(err);
        }
    }

    fn switch_scene(
        &mut self,
        path: &str,
        choice: LeaveScene,
        focus_field: Option<&Usage>,
    ) -> Result<(), String> {
        let selection = self.state.selection();
        let pin = self.state.inspector_pin();
        let previous = self.state.replace_scene(path, choice, focus_field)?;
        if let Some(file) = previous.filter(|_| choice != LeaveScene::Discard) {
            self.remember_view(file, selection, pin);
        }
        self.reset_scene_panels();
        if let Some(v) = &mut self.viewport {
            v.renderer.reset_taa_history();
        }
        self.status = Some(format!("Opened scene {path}"));
        self.return_to_view(focus_field.is_some());
        if let Some(row) = focus_field {
            self.show_inspector();
            self.reveal_resource(row.entity, row.slot);
        }
        Ok(())
    }

    pub(super) fn scene_prompt(&mut self, ctx: &egui::Context) {
        if self.close_confirmed {
            return;
        }
        let closing = ctx.input(|i| i.viewport().close_requested());
        if closing && !self.can_leave_project() {
            self.prompt = None;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return;
        }
        if closing && !matches!(self.prompt, Some(Prompt::Scene(_))) {
            self.windows.close(super::windows::Tab::PrefabReview);
            self.prompt = None;
        }
        if closing && self.state.is_dirty() {
            // eframe 收到关闭事件默认会退出。即使对话框已打开，重复请求仍须取消。
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if let Some(Prompt::Scene(prompt)) = &mut self.prompt {
                if matches!(prompt.destination, Destination::Switch(_)) {
                    prompt.error = None;
                }
                prompt.destination = Destination::Close;
            } else {
                self.prompt = Some(Prompt::Scene(ScenePrompt::new(
                    Destination::Close,
                    &self.state,
                )));
            }
        }
        let mut prompt = match self.prompt.take() {
            Some(Prompt::Scene(prompt)) => prompt,
            Some(Prompt::NewObject(panel)) => return self.show_new_object(ctx, panel),
            Some(Prompt::Component(panel)) => return self.show_component_picker(ctx, panel),
            None => return,
        };
        let Some(choice) = prompt.show(ctx, &self.state, self.location.as_ref()) else {
            self.prompt = Some(Prompt::Scene(prompt));
            return;
        };
        ctx.request_repaint();
        let leave = match choice {
            Choice::Cancel => return,
            Choice::Review => {
                // 评审只保留草稿，不把之前的关闭或切场请求带进非模态窗口。
                self.request_tab(super::windows::Tab::Changes);
                return;
            }
            Choice::Copy => {
                if self.state.current_scene().is_some() {
                    self.request_project_copy();
                } else {
                    self.request_first_save();
                }
                return;
            }
            Choice::Save if self.state.path().is_none() => {
                if self.state.is_playing() {
                    self.state.stop();
                }
                self.open_file_form(prompt.destination);
                return;
            }
            Choice::Save => LeaveScene::Save,
            Choice::Discard => LeaveScene::Discard,
        };
        let result = match &prompt.destination {
            Destination::Switch(request) => self.switch_project(
                ctx,
                request,
                (leave == LeaveScene::Save).then_some(SaveTarget::Current),
            ),
            Destination::Scene(path, row) => self.switch_scene(path, leave, row.as_deref()),
            Destination::Close | Destination::Stay if leave == LeaveScene::Save => {
                self.save_draft(SaveTarget::Current)
            }
            _ => Ok(()),
        };
        if let Err(err) = result {
            prompt.error = Some(if err.starts_with("Save failed.") {
                SAVE_ERROR.into()
            } else if err.is_ascii() {
                err
            } else {
                "Could not open the target. Check its files and try again.".into()
            });
            self.prompt = Some(Prompt::Scene(prompt));
        } else if matches!(prompt.destination, Destination::Close) {
            self.close_confirmed = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    pub(super) fn save_draft(&mut self, target: SaveTarget<'_>) -> Result<(), String> {
        if self.state.is_playing() {
            self.state.stop();
        }
        match target {
            SaveTarget::Current => self.state.save()?,
            SaveTarget::New(path) => self.state.save_as(path)?,
        }
        self.status = Some("Saved".to_owned());
        Ok(())
    }
}
