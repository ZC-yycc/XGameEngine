//! 目录和收藏只从当前索引取值。即使配置被手改，也不会从它指定的位置读资产。
use super::{egui, icon, Icon, GOLD, MUTED};
use crate::app::personal;
use egui::{Button, Ui};
use std::{collections::BTreeSet, path::PathBuf};

#[derive(Default)]
pub(super) struct Folders {
    pub open: bool,
    pub current: String,
    paths: BTreeSet<String>,
    collapsed: BTreeSet<String>,
    back: Vec<String>,
    forward: Vec<String>,
    pinned: BTreeSet<String>,
    file: Option<PathBuf>,
    invalid_pins: bool,
    pub reveal: bool,
}

pub(super) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |p| p.0)
}

impl Folders {
    pub fn refresh(&mut self, mut paths: BTreeSet<String>, file: Option<PathBuf>) {
        for path in paths.clone() {
            for (end, _) in path.match_indices('/') {
                paths.insert(path[..end].to_owned());
            }
        }
        if file != self.file {
            self.file = file;
            self.invalid_pins = false;
            self.pinned = self
                .file
                .as_ref()
                .and_then(|p| match personal::load(p, |_: &BTreeSet<String>| true) {
                    Ok(pins) => pins,
                    Err(_) => {
                        self.invalid_pins = true;
                        None
                    }
                })
                .unwrap_or_default();
        }
        if !paths.contains(&self.current) {
            self.current.clear();
        }
        self.back.retain(|p| p.is_empty() || paths.contains(p));
        self.forward.retain(|p| p.is_empty() || paths.contains(p));
        self.collapsed.retain(|p| paths.contains(p));
        self.paths = paths;
    }

    pub fn contains(&self, path: &str) -> bool {
        self.current.is_empty()
            || path
                .strip_prefix(&self.current)
                .is_some_and(|p| p.starts_with('/'))
    }

    pub fn visit(&mut self, path: &str) {
        if path == self.current || (!path.is_empty() && !self.paths.contains(path)) {
            return;
        }
        if self.back.len() >= 100 {
            self.back.remove(0);
        }
        self.back
            .push(std::mem::replace(&mut self.current, path.to_owned()));
        self.forward.clear();
        self.expand();
    }

    fn expand(&mut self) {
        for (end, _) in self.current.match_indices('/') {
            self.collapsed.remove(&self.current[..end]);
        }
        self.reveal = true;
    }

    fn pin(&mut self, status: &mut Option<String>) {
        if self.invalid_pins {
            *status = Some(
                "Cannot read favorites. Check the settings file and reopen the project.".into(),
            );
            return;
        }
        let mut pins = self.pinned.clone();
        if !pins.remove(&self.current) {
            pins.insert(self.current.clone());
        }
        if let Some(path) = &self.file {
            if !serde_json::to_vec_pretty(&pins).is_ok_and(|bytes| bytes.len() <= 8192)
                || !personal::save(path, &pins)
            {
                *status =
                    Some("Cannot save favorites. Check storage or remove an existing pin.".into());
                return;
            }
        }
        self.pinned = pins;
    }

    pub fn bar(&mut self, ui: &mut Ui, status: &mut Option<String>) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.back.is_empty(), Button::new("Back"))
                .clicked()
            {
                self.forward.push(std::mem::replace(
                    &mut self.current,
                    self.back.pop().unwrap(),
                ));
                self.expand();
            }
            if ui
                .add_enabled(!self.forward.is_empty(), Button::new("Forward"))
                .clicked()
            {
                self.back.push(std::mem::replace(
                    &mut self.current,
                    self.forward.pop().unwrap(),
                ));
                self.expand();
            }
            let title = if self.pinned.contains(&self.current) {
                "Unpin"
            } else {
                "Pin"
            };
            if ui
                .add_enabled(!self.current.is_empty(), Button::new(title))
                .on_hover_text("Toggle this folder in Favorites")
                .clicked()
            {
                self.pin(status);
            }
            ui.separator();
            let mut jump = None;
            egui::ScrollArea::horizontal()
                .id_salt("crumbs")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(self.current.is_empty(), "All Assets")
                            .clicked()
                        {
                            jump = Some(String::new());
                        }
                        let mut dir = String::new();
                        for part in self.current.split('/').filter(|p| !p.is_empty()) {
                            ui.colored_label(MUTED, "/");
                            if !dir.is_empty() {
                                dir.push('/');
                            }
                            dir.push_str(part);
                            let leaf = dir == self.current;
                            let r = ui.selectable_label(leaf, part).on_hover_text(&dir);
                            if leaf && self.reveal {
                                r.scroll_to_me(Some(egui::Align::Max));
                            }
                            if r.clicked() {
                                jump = Some(dir.clone());
                            }
                        }
                    });
                });
            if let Some(path) = jump {
                self.visit(&path);
            }
        });
    }

    pub fn tree(&mut self, ui: &mut Ui) {
        let mut jump = None;
        let mut fold = None;
        egui::ScrollArea::vertical()
            .id_salt("asset-folders")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let pins: Vec<_> = self.pinned.intersection(&self.paths).collect();
                if !pins.is_empty() {
                    ui.strong("Favorites");
                    for path in pins {
                        if ui
                            .add(Button::new(path).selected(*path == self.current).truncate())
                            .on_hover_text(path)
                            .clicked()
                        {
                            jump = Some(path.clone());
                        }
                    }
                    ui.separator();
                }
                for path in &self.paths {
                    if path
                        .match_indices('/')
                        .any(|(i, _)| self.collapsed.contains(&path[..i]))
                    {
                        continue;
                    }
                    ui.push_id(path, |ui| {
                        ui.horizontal(|ui| {
                            let level = path.matches('/').count().min(5);
                            ui.add_space(10. * level as f32);
                            let prefix = format!("{path}/");
                            if self
                                .paths
                                .range(prefix.clone()..)
                                .next()
                                .is_some_and(|v| v.starts_with(&prefix))
                            {
                                let folded = self.collapsed.contains(path);
                                if ui.small_button(if folded { "▶" } else { "▼" }).clicked() {
                                    fold = Some(path.clone());
                                }
                            } else {
                                icon(ui, Icon::Folder, GOLD);
                            }
                            let active = *path == self.current;
                            let name = path.rsplit('/').next().unwrap_or(path);
                            let r = ui
                                .add(Button::new(name).frame(active).selected(active).truncate())
                                .on_hover_text(path);
                            if self.reveal && active {
                                r.scroll_to_me(Some(egui::Align::Center));
                            }
                            if r.clicked() {
                                jump = Some(path.clone());
                            }
                        })
                    });
                }
            });
        self.reveal = false;
        if let Some(path) = fold {
            if !self.collapsed.remove(&path) {
                self.collapsed.insert(path);
            }
        }
        if let Some(path) = jump {
            self.visit(&path);
        }
    }
}
