//! 工程管理窗口。只读预览独立于场景，确认离开后才切换会话。
use super::{
    project::{display_path, path_label},
    scene_prompt::line_input,
    theme::*,
    windows::Tab,
    EditorApp,
};
use crate::EditorState;
use eframe::egui::{self, RichText, Ui};
use std::path::{Path, PathBuf};
use xgc_store::ProjectSession;
use xgc_world::World;

mod collect;
mod directory;

type Preview = Result<(PathBuf, String), &'static str>;

fn creation_target(path: &Path, first: &str) -> Preview {
    use xgc_store::project::CreationIssue;
    if matches!(
        path.to_string_lossy().rsplit(['/', '\\']).next(),
        Some("" | "." | "..")
    ) {
        return Err("Enter the project name.");
    }
    ProjectSession::preview_creation(path, first).map_err(|err| match err {
        CreationIssue::Folder => {
            "Choose an existing parent outside projects and releases. Check the folder name."
        }
        CreationIssue::Occupied => {
            "Choose a new or empty folder. Links and existing files are protected."
        }
        CreationIssue::FirstScene => {
            "Enter a single scene name without folders or a prefab suffix."
        }
    })
}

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
    other_path: String,
    invalid_name: Option<String>,
    browse: Option<directory::Browser>,
    preview: Option<Preview>,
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
        if self.can_leave_project() {
            self.open_tab(Tab::Projects);
        }
    }

    fn project_form(&self) -> Box<ProjectManager> {
        Box::new(ProjectManager {
            focus: true,
            recent: self
                .recent
                .roots()
                .iter()
                .map(|p| (p.clone(), p.join("project.xgc").is_file()))
                .collect(),
            ..Default::default()
        })
    }

    pub(super) fn show_projects(&mut self, ui: &mut Ui) {
        let mut panel = self
            .windows
            .manager
            .take()
            .unwrap_or_else(|| self.project_form());
        let mut request = None;
        let mut cancel = false;
        let editable = !self.state.is_playing() && self.prompt.is_none();
        if editable {
            if let Some(path) = ui.input(|i| i.raw.dropped_files.first()?.path.clone()) {
                // 拖放只回填表单，不绕过确认，也不写入目录。
                if path.file_name().is_some_and(|name| name == "project.xgc") && !panel.opening {
                    panel.mode(true, None);
                }
                panel.set_path(display_path(&path));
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
                                panel.form(ui);
                            });
                            ui.separator();
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width());
                                request = panel.recent_list(ui);
                            });
                        });
                    } else {
                        panel.form(ui);
                        ui.separator();
                        request = panel.recent_list(ui);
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
                    if tool(ui, icon, label, INK, ready).clicked() {
                        let previous = panel.request();
                        panel.refresh();
                        let current = panel.request();
                        if previous.as_ref().map(|p| &p.path) == current.as_ref().map(|p| &p.path) {
                            request = current;
                        } else if current.is_some() {
                            panel.error = Some("Folder changed. Review the new location.".into());
                        }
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
                    match self.switch_project(ui.ctx(), &request, None) {
                        Ok(()) => return,
                        Err(err) => panel.error = Some(err),
                    }
                }
            }
        }
        self.windows.manager = Some(panel);
    }

    pub(super) fn switch_project(
        &mut self,
        ctx: &egui::Context,
        request: &ProjectRequest,
        save: Option<&str>,
    ) -> Result<(), String> {
        if self.state.is_playing() {
            return Err("Stop Play before switching projects".into());
        }
        let path = &request.path;
        let (next, replaced) = match &request.action {
            Action::Open { replaced } => {
                if !path.is_dir() && path.file_name().is_none_or(|name| name != "project.xgc") {
                    return Err("Choose a project folder or project.xgc".into());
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
                // 不能因目标在确认期间被占用，先把原场景落盘。确认时还要核对解析后的父目录。
                if creation_target(path, first)?.0 != *path {
                    return Err("Folder changed. Review the new location.".into());
                }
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
                .map_err(|_| "Could not create project. Check permissions and folder contents.")?;
                (EditorState::open(project.manifest_path())?, None)
            }
        };
        self.state = next;
        // 命令行授权只供启动时指定的工程使用。
        self.play_trust = Default::default();
        self.status = Some(format!("Opened project  {}", display_path(path)));
        self.project_changed(ctx, replaced);
        Ok(())
    }
}

impl ProjectManager {
    fn mode(&mut self, opening: bool, replaced: Option<PathBuf>) {
        if opening != self.opening {
            std::mem::swap(&mut self.other_path, &mut self.path);
        }
        if opening && (replaced.is_some() || self.replaced.is_some()) {
            self.path.clear();
        }
        self.opening = opening;
        self.replaced = replaced;
        self.browse = None;
        self.error = None;
        self.focus = true;
        self.preview = None;
    }

    fn first_scene(&self) -> &str {
        if self.first.trim().is_empty() {
            "Main"
        } else {
            self.first.trim()
        }
    }

    fn set_path(&mut self, path: String) {
        if !self.opening {
            self.invalid_name = None;
        }
        self.path = path;
        self.browse = None;
        self.preview = None;
        self.error = None;
    }

    fn refresh(&mut self) {
        let path = Path::new(&self.path);
        self.error = None;
        self.preview = Some(if !self.opening && self.invalid_name.is_some() {
            Err("Use a single folder name.")
        } else if !path.is_absolute() {
            Err("Enter an absolute path or choose Browse.")
        } else if self.opening {
            if path.join("project.xgc").is_file()
                || (path.file_name().is_some_and(|n| n == "project.xgc") && path.is_file())
            {
                Ok((path.to_owned(), String::new()))
            } else {
                Err("Choose a project folder or its project.xgc file.")
            }
        } else {
            creation_target(path, self.first_scene())
        });
    }

    fn request(&self) -> Option<ProjectRequest> {
        let (path, _) = self.preview.as_ref()?.as_ref().ok()?;
        let action = if self.opening {
            Action::Open {
                replaced: self.replaced.clone(),
            }
        } else {
            Action::Create {
                first: self.first_scene().to_owned(),
                template: self.template,
            }
        };
        Some(ProjectRequest {
            path: path.clone(),
            action,
        })
    }

    fn form(&mut self, ui: &mut Ui) {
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
            path_label(ui, &path, self.recent.iter().map(|(p, _)| p), None, INK)
                .on_hover_text(path);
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
                self.browse = Some(directory::Browser::new(Path::new(&self.path)));
            }
        });
        if !self.opening {
            if before.0 != self.path {
                self.invalid_name = None;
            }
            ui.columns(2, |cols| {
                cols[0].label("Project name");
                let start = self.path.rfind(['/', '\\']).map_or(0, |i| i + 1);
                let mut name = self
                    .invalid_name
                    .clone()
                    .unwrap_or_else(|| self.path[start..].to_string());
                line_input(&mut cols[0], &mut name, "Folder name", false);
                if name != self.invalid_name.as_deref().unwrap_or(&self.path[start..]) {
                    self.preview = None;
                    if name.contains(['/', '\\']) {
                        self.invalid_name = Some(name);
                    } else {
                        self.invalid_name = None;
                        self.path.replace_range(start.., &name);
                    }
                }
                cols[1].label("First scene");
                line_input(&mut cols[1], &mut self.first, "Main", false);
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.template, Template::Empty, "Empty");
                ui.selectable_value(&mut self.template, Template::Demo, "Sample");
                ui.selectable_value(&mut self.template, Template::Collect, "Collect");
                ui.colored_label(MUTED, "Edit controls in input.ron.")
                    .on_hover_text("WASD to move, Space to jump, E to interact, R to return. Scripts handle actions.");
            });
            ui.colored_label(MUTED, match self.template {
                Template::Empty => "Start with an empty scene. No native plugins required.",
                Template::Demo => "Camera and blue plane. No native plugins required.",
                Template::Collect => "Move Star to edit the route. Collect stars with WASD in Play. Progress saves automatically.",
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

    fn recent_list(&mut self, ui: &mut Ui) -> Option<ProjectRequest> {
        let mut action = None;
        ui.horizontal(|ui| {
            icon(ui, Icon::Undo, MUTED);
            ui.strong("Recent Projects");
        });
        if self.recent.is_empty() {
            ui.add_space(32.);
            ui.vertical_centered(|ui| {
                ui.colored_label(MUTED, "No recent projects");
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
                            let label = if *found { "Open Recent" } else { "Locate" };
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
