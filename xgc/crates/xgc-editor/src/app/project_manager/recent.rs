//! 最近工程按清单快照确认目标。显示时只解析清单，不借此加载组件或恢复场景事务。
use super::*;
use crate::app::project::Location;
use xgc_base::GameId;
use xgc_store::project::RecentProjects;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Identity {
    file: PathBuf,
    game: GameId,
    name: String,
    kind: &'static str,
    entry: String,
}

impl Identity {
    pub(super) fn read(path: &Path) -> Result<Self, &'static str> {
        let path = if path.is_dir() {
            path.join("project.xgc")
        } else {
            path.to_owned()
        };
        let file = path.canonicalize().map_err(|_| "Missing")?;
        if file.file_name().is_none_or(|n| n != "project.xgc") {
            return Err("Invalid");
        }
        let data = xgc_store::load_project(&file).map_err(|_| "Invalid")?;
        Ok(Self {
            kind: Location::kind(&file),
            file,
            name: data.name,
            game: data.game_id,
            entry: data.scene_catalog.entry_scene,
        })
    }

    pub(super) fn label(&self, ui: &mut Ui) {
        ui.add(
            egui::Label::new(format!(
                "{}  ·  {}  ·  {}",
                self.kind,
                self.name,
                &self.game.as_str()[..8]
            ))
            .truncate(),
        )
        .on_hover_text(format!("{}\n{}", self.entry, self.game));
    }

    pub(super) fn open(&self, path: &Path) -> Result<EditorState, String> {
        let next = EditorState::open(path).map_err(|_| {
            "Could not load the startup scene. Check the project and its dependencies."
        })?;
        let session = next
            .project
            .as_ref()
            .ok_or("Expected a project manifest.")?;
        let manifest = session.manifest();
        if self.game != manifest.game_id
            || self.name != manifest.name
            || self.entry != manifest.scene_catalog.entry_scene
            || self.file != session.manifest_path()
            || self.kind != Location::kind(session.manifest_path())
        {
            return Err("Project changed. Cancel and review the location.".into());
        }
        Ok(next)
    }

    pub(super) fn verify(&self, path: &Path) -> Result<(), String> {
        if Self::read(path).as_ref() != Ok(self) {
            return Err("Project changed. Refresh and review the location.".into());
        }
        Ok(())
    }
}

struct Recent {
    root: PathBuf,
    path: String,
    info: Result<Identity, &'static str>,
}

impl Recent {
    fn read(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            path: display_path(root),
            info: Identity::read(root),
        }
    }

    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.path.to_lowercase().contains(query)
            || match &self.info {
                Ok(identity) => {
                    identity.name.to_lowercase().contains(query)
                        || identity.kind.to_lowercase().contains(query)
                        || identity.game.as_str().contains(query)
                }
                Err(status) => status.to_lowercase().contains(query),
            }
    }
}

#[derive(Default)]
pub(super) struct List {
    items: Vec<Recent>,
    query: String,
}

impl List {
    pub(super) fn load(&mut self, recent: &RecentProjects) {
        self.items = recent
            .roots()
            .iter()
            .map(|root| Recent::read(root))
            .collect();
    }

    pub(super) fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.items.iter().map(|row| &row.root)
    }
}

enum Selection {
    Open(PathBuf, Identity),
    Locate(PathBuf),
    Pin(PathBuf, bool),
}

impl ProjectManager {
    pub(super) fn recent_list(
        &mut self,
        ui: &mut Ui,
        recent: &mut RecentProjects,
    ) -> Option<ProjectRequest> {
        ui.horizontal(|ui| {
            ui.strong("Recent Projects");
            ui.allocate_ui(
                egui::vec2((ui.available_width() - 104.).max(116.), 25.),
                |ui| {
                    search(ui, &mut self.recent.query, "Find projects");
                },
            );
            if tool(ui, Icon::Refresh, "Refresh", BLUE, false).clicked() {
                if recent.reload().is_ok() {
                    self.recent.load(recent);
                    self.error = None;
                } else {
                    self.error =
                        Some("Could not refresh recent projects. Check the history file.".into());
                }
            }
        });
        if self.recent.items.is_empty() {
            ui.colored_label(MUTED, "No recent projects");
            return None;
        }
        let query = self.recent.query.trim().to_lowercase();
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt(("recent", &query))
            .max_height(ui.available_height().clamp(176., 510.))
            .show(ui, |ui| {
                let mut any = false;
                for row in self.recent.items.iter().filter(|r| r.matches(&query)) {
                    any = true;
                    let pinned = recent.is_pinned(&row.root);
                    ui.push_id(&row.root, |ui| {
                        ui.horizontal(|ui| {
                            let name = row.root.file_name().unwrap_or_default().to_string_lossy();
                            let width = (ui.available_width() - 204.).max(110.);
                            ui.allocate_ui_with_layout(
                                egui::vec2(width, 27.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_width(width);
                                    let kind = match &row.info {
                                        Ok(id) => id.kind,
                                        Err(msg) => *msg,
                                    };
                                    let color = match kind {
                                        "Source project" => GREEN,
                                        "Standalone" => MUTED,
                                        _ => GOLD,
                                    };
                                    ui.colored_label(color, kind);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(name.as_ref()).strong().color(INK),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&row.path);
                                },
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(114., 27.),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.set_width(114.);
                                            match &row.info {
                                                Ok(id) => {
                                                    if tool(
                                                        ui,
                                                        Icon::Folder,
                                                        "Open Recent",
                                                        BLUE,
                                                        false,
                                                    )
                                                    .on_hover_text(format!(
                                                        "{}\n{}\n{}\n{}",
                                                        id.name, row.path, id.entry, id.game
                                                    ))
                                                    .clicked()
                                                    {
                                                        action = Some(Selection::Open(
                                                            row.root.clone(),
                                                            id.clone(),
                                                        ));
                                                    }
                                                }
                                                Err(_) => {
                                                    if tool(ui, Icon::Folder, "Locate", GOLD, false)
                                                        .clicked()
                                                    {
                                                        action = Some(Selection::Locate(
                                                            row.root.clone(),
                                                        ));
                                                    }
                                                }
                                            }
                                        },
                                    );
                                    if tool(
                                        ui,
                                        Icon::Pin,
                                        if pinned { "Unpin" } else { "Pin" },
                                        GOLD,
                                        pinned,
                                    )
                                    .clicked()
                                    {
                                        action = Some(Selection::Pin(row.root.clone(), !pinned));
                                    }
                                },
                            );
                        });
                        ui.horizontal(|ui| {
                            if let Ok(identity) = &row.info {
                                ui.colored_label(MUTED, &identity.game.as_str()[..8])
                                    .on_hover_text(format!("Game ID  {}", identity.game));
                            }
                            let name = row.info.as_ref().ok().map(|i| i.name.as_str());
                            path_label(ui, &row.path, self.recent.paths(), name, MUTED)
                                .on_hover_text(&row.path);
                        });
                        ui.separator();
                    });
                }
                if !any {
                    ui.colored_label(MUTED, "No matching projects");
                }
            });
        match action? {
            Selection::Open(path, identity) => {
                if let Err(error) = identity.verify(&path) {
                    self.error = Some(error);
                    return None;
                }
                Some(ProjectRequest {
                    action: Action::Open {
                        replaced: Some(path.clone()),
                        identity: Box::new(identity),
                    },
                    path,
                })
            }
            Selection::Locate(path) => {
                self.mode(true, Some(path));
                ui.ctx().request_repaint();
                None
            }
            Selection::Pin(path, pin) => {
                if recent.set_pinned(&path, pin).is_ok() {
                    self.recent.load(recent);
                    self.error = None;
                } else {
                    self.error =
                        Some("Could not change the pin. Refresh the list and try again.".into());
                }
                None
            }
        }
    }
}
