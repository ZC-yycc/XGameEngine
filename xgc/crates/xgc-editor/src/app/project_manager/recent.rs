//! 最近工程按清单快照确认目标。显示时只解析清单，不借此加载组件或恢复场景事务。
use super::*;
use xgc_store::project::RecentProjects;

impl Identity {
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
}

use std::path::PathBuf;
enum Selection {
    Open(PathBuf),
    Locate(PathBuf),
    Pin(PathBuf, bool),
}

impl ProjectForm {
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
                self.error = self.recent.refresh(recent).err();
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
                                                        action =
                                                            Some(Selection::Open(row.root.clone()));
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
            Selection::Open(path) => match self.recent.open(path) {
                Ok(request) => Some(request),
                Err(error) => {
                    self.error = Some(error);
                    None
                }
            },
            Selection::Locate(path) => {
                match self.recent.locate(&path) {
                    Ok(()) => {
                        self.mode(true, Some(path));
                        ui.ctx().request_repaint();
                    }
                    Err(error) => self.error = Some(error),
                }
                None
            }
            Selection::Pin(path, pin) => {
                self.error = self.recent.pin(recent, &path, pin).err();
                None
            }
        }
    }
}
