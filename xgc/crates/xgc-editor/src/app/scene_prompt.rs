//! 场景离开确认。窗口请求只保存意图，确认时才允许写入或放弃当前草稿。
use super::{navigation::Orbit, theme::*, EditorApp};
use crate::{scene_ops::LeaveScene, EditorState};
use eframe::egui::{self, RichText, ViewportCommand};
use std::path::Path;

enum Destination {
    Stay,
    Scene(String),
    Close,
}

pub(super) struct ScenePrompt {
    destination: Destination,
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
            path: String::new(),
            error: None,
        }
    }

    fn show(&mut self, ctx: &egui::Context, state: &EditorState) -> Option<Choice> {
        let mut choice = None;
        let dialog = egui::Modal::new(egui::Id::new("scene-save"))
            .backdrop_color(egui::Color32::from_black_alpha(145))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| {
                ui.set_width(464.);
                ui.spacing_mut().item_spacing.y = 9.;
                let (title, save, discard) = match self.destination {
                    Destination::Stay => ("保存场景", "保存", None),
                    Destination::Scene(_) => ("有未保存的改动", "保存并打开", Some("放弃并打开")),
                    Destination::Close => ("有未保存的改动", "保存并关闭", Some("放弃并关闭")),
                };
                ui.horizontal(|ui| {
                    icon(ui, Icon::Layers, GOLD);
                    ui.label(RichText::new(title).size(18.).strong().color(INK));
                });
                if let Some(path) = state.path() {
                    ui.label(RichText::new("当前场景").color(MUTED));
                    let path = path.to_string_lossy();
                    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
                    egui::Frame::none()
                        .fill(FIELD)
                        .inner_margin(9.)
                        .rounding(4.)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(RichText::new(path).color(INK))
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                } else {
                    ui.label("输入新场景的 .json 文件路径，已有文件不会被覆盖。");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.path)
                            .desired_width(f32::INFINITY)
                            .hint_text(r"D:\MyGame\scene.json"),
                    );
                }
                if let Destination::Scene(path) = &self.destination {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(MUTED, "即将打开");
                        ui.strong(path);
                    });
                }
                if state.is_playing() {
                    ui.colored_label(GOLD, "保存并关闭会先停止播放，只保存进入 Play 前的编辑。");
                }
                if let Some(err) = &self.error {
                    ui.colored_label(AXES[0], err);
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
                        if tool(ui, Icon::Close, "取消", MUTED, false).clicked() {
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
    pub(super) fn request_first_save(&mut self) {
        self.prompt = Some(ScenePrompt::new(Destination::Stay));
    }

    pub(super) fn request_scene(&mut self, path: String) {
        if self.state.is_dirty() && !self.state.is_playing() {
            self.prompt = Some(ScenePrompt::new(Destination::Scene(path)));
        } else if let Err(err) = self.switch_scene(&path, LeaveScene::RequireClean) {
            self.status = Some(err);
        }
    }

    fn switch_scene(&mut self, path: &str, choice: LeaveScene) -> Result<(), String> {
        self.state.replace_scene(path, choice)?;
        self.object_query.clear();
        self.field_query.clear();
        self.tree = Default::default();
        self.last_selection = None;
        self.gizmo = None;
        self.orbit = Orbit::from_world(self.state.world());
        if let Some(v) = &mut self.viewport {
            v.renderer.reset_taa_history();
        }
        self.status = Some(format!("已打开场景 {path}"));
        Ok(())
    }

    pub(super) fn scene_prompt(&mut self, ctx: &egui::Context) {
        if self.close_confirmed {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.state.is_dirty() {
            // eframe 收到关闭事件默认会退出。即使对话框已打开，重复请求仍须取消。
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if let Some(prompt) = &mut self.prompt {
                prompt.destination = Destination::Close;
            } else {
                self.prompt = Some(ScenePrompt::new(Destination::Close));
            }
        }
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        let Some(choice) = prompt.show(ctx, &self.state) else {
            self.prompt = Some(prompt);
            return;
        };
        ctx.request_repaint();
        let leave = match choice {
            Choice::Cancel => return,
            Choice::Save => LeaveScene::Save,
            Choice::Discard => LeaveScene::Discard,
        };
        let result = match &prompt.destination {
            Destination::Scene(path) => self.switch_scene(path, leave),
            Destination::Close | Destination::Stay if leave == LeaveScene::Save => {
                self.save_draft(&prompt.path)
            }
            _ => Ok(()),
        };
        if let Err(err) = result {
            prompt.error = Some(err);
            self.prompt = Some(prompt);
        } else if matches!(prompt.destination, Destination::Close) {
            self.close_confirmed = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn save_draft(&mut self, path: &str) -> Result<(), String> {
        let path = Path::new(path.trim());
        if self.state.path().is_none()
            && !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        {
            return Err("请输入以 .json 结尾的文件路径".into());
        }
        if self.state.is_playing() {
            self.state.stop();
        }
        if self.state.path().is_some() {
            self.state.save()?;
        } else {
            self.state.save_as(path)?;
        }
        self.status = Some("已保存".to_owned());
        Ok(())
    }
}
