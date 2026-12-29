//! 工程管理窗口。只在用户请求打开时接触目标，确认离开后才切换会话。
use super::{
    project::{display_path, path_label},
    scene_prompt::{line_input, Prompt},
    theme::*,
    EditorApp,
};
use crate::EditorState;
use eframe::egui::{self, RichText, Ui};
use std::path::{Path, PathBuf};
use xgc_store::ProjectSession;
use xgc_world::World;

mod collect;

#[derive(Clone, Copy, Default, PartialEq)]
enum Template {
    #[default]
    Empty,
    Demo,
    Collect,
}

#[derive(Default)]
pub(super) struct ProjectManager {
    opening: bool,
    path: String,
    focus: bool,
    first: String,
    template: Template,
    replaced: Option<PathBuf>,
    recent: Vec<(PathBuf, bool)>,
    error: Option<String>,
}

pub(super) struct ProjectRequest {
    pub path: PathBuf,
    action: Action,
}
enum Action {
    Open { replaced: Option<PathBuf> },
    Create { first: String, template: Template },
}

impl EditorApp<'_> {
    pub(super) fn request_projects(&mut self) {
        let recent = self
            .recent
            .roots()
            .iter()
            .map(|p| (p.clone(), p.join("project.xgc").is_file()))
            .collect();
        self.prompt = Some(Prompt::Projects(Box::new(ProjectManager {
            focus: true,
            recent,
            ..Default::default()
        })));
    }

    pub(super) fn show_projects(&mut self, ctx: &egui::Context, mut panel: Box<ProjectManager>) {
        let mut cancel = false;
        let mut request = None;
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.first()?.path.clone()) {
            // 拖入只回填目标。即使拖入的是已存在的清单，也必须点击打开并确认当前草稿。
            if path.file_name().is_some_and(|name| name == "project.xgc") {
                panel.opening = true;
            }
            panel.path = display_path(&path);
            panel.error = None;
        }
        let dialog = egui::Modal::new(egui::Id::new("projects"))
            .backdrop_color(egui::Color32::from_black_alpha(145))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| {
                ui.set_width(748.);
                ui.spacing_mut().item_spacing.y = 9.;
                ui.horizontal(|ui| {
                    icon(ui, Icon::Folder, GOLD);
                    ui.label(RichText::new("工程管理").strong().size(18.).color(INK));
                });
                ui.separator();
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(407.);
                        ui.set_min_height(232.);
                        panel.form(ui);
                    });
                    let (line, _) =
                        ui.allocate_exact_size(egui::vec2(12., 232.), egui::Sense::hover());
                    ui.painter().vline(
                        line.center().x,
                        line.y_range(),
                        egui::Stroke::new(1., BORDER),
                    );
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        request = panel.recent_list(ui);
                    });
                });
                if let Some(err) = &panel.error {
                    ui.add(egui::Label::new(RichText::new(err).color(AXES[0])).wrap());
                }
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (icon, label) = if panel.opening {
                        (Icon::Folder, "打开")
                    } else {
                        (Icon::New, "创建工程")
                    };
                    if tool(ui, icon, label, INK, true).clicked() {
                        let action = if panel.opening {
                            Action::Open {
                                replaced: panel.replaced.clone(),
                            }
                        } else {
                            let first = if panel.first.trim().is_empty() {
                                "Main"
                            } else {
                                panel.first.trim()
                            };
                            Action::Create {
                                first: first.to_owned(),
                                template: panel.template,
                            }
                        };
                        request = Some(ProjectRequest {
                            path: PathBuf::from(panel.path.trim()),
                            action,
                        });
                    }
                    cancel = tool(ui, Icon::Close, "取消", MUTED, false).clicked();
                });
            });
        if cancel || dialog.should_close() {
            return;
        }
        if let Some(request) = request {
            if !request.path.is_absolute() {
                panel.error = Some("请输入工程文件夹的绝对路径".into());
            } else if self.state.is_dirty() {
                self.confirm_switch(request);
                return;
            } else {
                match self.switch_project(ctx, &request, None) {
                    Ok(()) => return,
                    Err(err) => panel.error = Some(err),
                }
            }
        }
        self.prompt = Some(Prompt::Projects(panel));
    }

    pub(super) fn switch_project(
        &mut self,
        ctx: &egui::Context,
        request: &ProjectRequest,
        save: Option<&str>,
    ) -> Result<(), String> {
        if self.state.is_playing() {
            return Err("请先停止 Play 再切换工程".into());
        }
        let path = &request.path;
        let (next, replaced) = match &request.action {
            Action::Open { replaced } => {
                if !path.is_dir() && path.file_name().is_none_or(|name| name != "project.xgc") {
                    return Err("请选择工程目录或 project.xgc 文件".into());
                }
                // 先验证目标。保存后重新打开，以免再次选择当前工程时载入旧草稿。
                let mut next = EditorState::open(path)?;
                if let Some(draft) = save {
                    self.save_draft(draft)?;
                    next = EditorState::open(path)?;
                }
                (next, replaced.as_deref())
            }
            Action::Create { first, template } => {
                if let Some(draft) = save {
                    self.save_draft(draft)?;
                }
                let project = match template {
                    Template::Empty => ProjectSession::create(path, first, &World::new(), &[]),
                    Template::Demo => {
                        ProjectSession::create(path, first, EditorState::demo().world(), &[])
                    }
                    Template::Collect => {
                        ProjectSession::create(path, first, &collect::level()?, collect::ASSETS)
                    }
                }
                .map_err(|err| format!("新建工程失败：{err}"))?;
                (EditorState::open(project.manifest_path())?, None)
            }
        };
        self.state = next;
        // 命令行授权只供启动时指定的工程使用。
        self.play_trust = Default::default();
        self.status = Some(format!("已打开工程  {}", display_path(path)));
        self.project_changed(ctx, replaced);
        Ok(())
    }
}

impl ProjectManager {
    fn mode(&mut self, opening: bool, replaced: Option<PathBuf>) {
        self.opening = opening;
        self.replaced = replaced;
        self.error = None;
        self.path.clear();
        self.focus = true;
    }

    fn form(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if tool(ui, Icon::New, "新建工程", BLUE, !self.opening).clicked() && self.opening {
                self.mode(false, None);
            }
            if tool(ui, Icon::Folder, "打开工程", BLUE, self.opening).clicked()
                && (!self.opening || self.replaced.is_some())
            {
                self.mode(true, None);
            }
        });
        ui.add_space(4.);
        if self.opening {
            if let Some(old) = &self.replaced {
                ui.colored_label(GOLD, "重新定位缺失的工程");
                let path = display_path(old);
                path_label(ui, &path, self.recent.iter().map(|(p, _)| p), None, INK)
                    .on_hover_text(path);
            }
            ui.label("输入或拖入工程目录、project.xgc 文件");
        } else {
            ui.label("输入新文件夹路径，或拖入空文件夹");
        }
        line_input(
            ui,
            &mut self.path,
            r"D:\Games\MyGame",
            std::mem::take(&mut self.focus),
        );
        let mut dir = Path::new(self.path.trim());
        if self.opening && dir.file_name().is_some_and(|n| n == "project.xgc") {
            dir = dir.parent().unwrap_or(dir);
        }
        if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
            ui.horizontal(|ui| {
                ui.colored_label(
                    MUTED,
                    if self.opening {
                        "目标文件夹"
                    } else {
                        "工程名"
                    },
                );
                ui.add(egui::Label::new(RichText::new(name).strong().color(INK)).truncate())
                    .on_hover_text(&self.path);
            });
        } else {
            ui.colored_label(
                MUTED,
                if self.opening {
                    "请选择已有工程。"
                } else {
                    "使用文件夹名作为工程名。"
                },
            );
        }
        if self.opening {
            ui.colored_label(
                MUTED,
                "直接打开原工程，不复制资源。打开成功后更新最近工程。",
            );
        } else {
            ui.label("首个场景");
            line_input(ui, &mut self.first, "Main", false);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.template, Template::Empty, "空白");
                ui.selectable_value(&mut self.template, Template::Demo, "示例");
                ui.selectable_value(&mut self.template, Template::Collect, "收集关");
                ui.colored_label(MUTED, "基础键位写入 input.ron，可直接编辑。")
                    .on_hover_text("WASD 移动，空格跳跃，E 互动，R 返回。具体行为由脚本实现。");
            });
            ui.colored_label(
                MUTED,
                match self.template {
                    Template::Empty => "从零个实体开始，无需原生插件。",
                    Template::Demo => "包含相机和蓝色平面，无需原生插件。",
                    Template::Collect => {
                        "移动 Star 调整路线。点 Play 后用 WASD 收集星星，自动存档。"
                    }
                },
            );
        }
    }

    fn recent_list(&mut self, ui: &mut Ui) -> Option<ProjectRequest> {
        let mut action = None;
        ui.horizontal(|ui| {
            icon(ui, Icon::Undo, MUTED);
            ui.strong("最近工程");
        });
        if self.recent.is_empty() {
            ui.add_space(32.);
            ui.vertical_centered(|ui| {
                ui.colored_label(MUTED, "打开过的工程会出现在这里");
            });
            return None;
        }
        egui::ScrollArea::vertical()
            .max_height(198.)
            .id_salt("recent")
            .show(ui, |ui| {
                for (i, (root, found)) in self.recent.iter().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            let name = root.file_name().unwrap_or_default().to_string_lossy();
                            ui.allocate_ui(egui::vec2(ui.available_width() - 100., 24.), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(name.as_ref()).color(INK).strong(),
                                    )
                                    .truncate(),
                                );
                            });
                            let label = if *found { "进入" } else { "重新定位" };
                            if tool(
                                ui,
                                Icon::Folder,
                                label,
                                if *found { BLUE } else { GOLD },
                                false,
                            )
                            .clicked()
                            {
                                action = Some((root.clone(), *found));
                            }
                        });
                        let path = display_path(root);
                        path_label(ui, &path, self.recent.iter().map(|(p, _)| p), None, MUTED)
                            .on_hover_text(path);
                        ui.separator();
                    });
                }
            });
        let (path, found) = action?;
        if found {
            // 短路径打开后会得到实际目录名。成功切换时替换选中的历史项，
            // 否则同一工程会同时占两行，还会遮住与另一份工程真正不同的目录。
            Some(ProjectRequest {
                action: Action::Open {
                    replaced: Some(path.clone()),
                },
                path,
            })
        } else {
            self.mode(true, Some(path));
            ui.ctx().request_repaint();
            None
        }
    }
}
