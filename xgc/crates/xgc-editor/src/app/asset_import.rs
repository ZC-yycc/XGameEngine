//! 资源烘焙只读取工程文件，切换工程丢弃接收端。页签关闭、停靠和场景切换都保留本工程缓存。
use super::{theme::*, windows::Tab, EditorApp};
use crate::{AssetKind, EditorState};
use eframe::egui::{self, RichText, Ui};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};
mod library;
#[cfg(test)]
mod tests;
use library::{Batch, Counts, Item};

#[derive(Default)]
pub(super) struct Panel {
    indexed: bool,
    files: Vec<String>,
    items: BTreeMap<String, Item>,
    selected: String,
    reveal: bool,
    task: Option<Receiver<Batch>>,
    counts: Option<Counts>,
    preview: Option<egui::TextureHandle>,
    scan_issue: Option<String>,
    notice: Option<(bool, String)>,
}

impl EditorApp<'_> {
    pub(super) fn open_import(&mut self, path: String) {
        self.importer.select(path);
        self.importer.indexed = false;
        self.open_tab(Tab::Import);
    }

    pub(super) fn show_import(&mut self, ui: &mut Ui) {
        if self.state.is_playing() {
            ui.colored_label(GOLD, "Stop Play to import assets.");
            return;
        }
        let Some(root) = self.state.project_root() else {
            ui.label("Open a project first.");
            return;
        };
        let panel = &mut self.importer;
        panel.poll(ui.ctx());
        if !panel.indexed && panel.task.is_none() {
            panel.scan(&self.state);
        }
        let active = panel.task.is_none();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(active && !panel.files.is_empty(), |ui| {
                if ui
                    .button("Import All")
                    .on_hover_text("Check all listed sources and rebuild changed outputs")
                    .clicked()
                {
                    panel.start(root, ui.ctx(), true);
                }
                if ui.button("Import Selected").clicked() {
                    panel.start(root, ui.ctx(), false);
                }
            });
            if ui
                .add_enabled(active, egui::Button::new("Rescan"))
                .on_hover_text("Refresh the list of models and materials")
                .clicked()
            {
                panel.scan(&self.state);
            }
            if ui
                .add_enabled(
                    active && panel.counts.is_some(),
                    egui::Button::new("Clear Cache"),
                )
                .on_hover_text(
                    "Discard session previews and outputs. Keep sources and import options.",
                )
                .clicked()
            {
                panel.clear();
            }
            if panel.task.is_some() {
                ui.spinner();
                ui.label("Importing…");
            } else if let Some(c) = &panel.counts {
                ui.colored_label(GREEN, format!("Built {}", c.built));
                ui.label(format!("Reused {}", c.reused));
                if c.failed > 0 {
                    ui.colored_label(GOLD, format!("Failed {}", c.failed));
                }
                ui.colored_label(MUTED, format!("{:.1} ms", c.elapsed.as_secs_f64() * 1000.));
            } else {
                ui.colored_label(MUTED, "Session cache");
            }
        });
        ui.separator();
        if let Some(issue) = &panel.scan_issue {
            ui.colored_label(GOLD, issue);
        }
        if panel.files.is_empty() {
            ui.label("No models or materials found.");
            return;
        }
        let width = ui.available_width();
        let h = ui.available_height();
        if width >= 800. {
            ui.horizontal_top(|ui| {
                let w = (width * 0.32).min(446.);
                ui.allocate_ui_with_layout(
                    egui::vec2(w, h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| panel.list(ui, h),
                );
                ui.separator();
                panel.details(ui, root);
            });
        } else {
            panel.list(ui, (h * 0.31).clamp(52., 188.));
            ui.separator();
            panel.details(ui, root);
        }
    }
}

impl Panel {
    fn select(&mut self, path: String) {
        self.selected = path;
        self.reveal = true;
        self.preview = None;
        self.notice = None;
    }

    fn scan(&mut self, state: &EditorState) {
        let scan = state.browser_assets();
        self.indexed = true;
        self.scan_issue = scan.failed.map(|dir| format!("Incomplete scan   {dir}"));
        self.files = scan
            .files
            .into_iter()
            .filter(|a| matches!(a.kind, AssetKind::Material | AssetKind::Model))
            .map(|a| a.path)
            .collect();
        // 已导入后源文件被移走时，保留上次产物和错误定位，直到显式清缓存。
        for (path, item) in &mut self.items {
            if self.files.binary_search(path).is_err() && item.good.is_some() {
                item.error = Some("Source no longer indexed. Restore it and rescan.".into());
            }
        }
        self.items
            .retain(|k, v| v.good.is_some() || self.files.binary_search(k).is_ok());
        self.files.extend(self.items.keys().cloned());
        self.files.sort();
        self.files.dedup();
        for name in &self.files {
            self.items.entry(name.clone()).or_default();
        }
        if !self.selected.is_empty() && !self.items.contains_key(&self.selected) {
            self.scan_issue = Some(format!("Source unavailable   {}", self.selected));
            self.select(String::new());
        }
        if self.selected.is_empty() && !self.files.is_empty() {
            self.select(self.files[0].clone());
        }
    }

    fn clear(&mut self) {
        for item in self.items.values_mut() {
            item.good = None;
            item.error = None;
        }
        self.counts = None;
        self.preview = None;
        self.notice = None;
        self.indexed = false;
    }

    fn start(&mut self, root: &Path, ctx: &egui::Context, all: bool) {
        if self.task.is_some() {
            return;
        }
        let jobs = self
            .files
            .iter()
            .filter(|p| all || **p == self.selected)
            .map(|p| self.items[p].request(p))
            .collect();
        let (tx, rx) = mpsc::channel();
        let root = root.to_owned();
        let ctx = ctx.clone();
        self.notice = None;
        let result = std::thread::Builder::new()
            .name("asset-import".into())
            .spawn(move || {
                let _ = tx.send(Batch::run(&root, jobs));
                ctx.request_repaint();
            });
        if result.is_ok() {
            self.task = Some(rx);
        } else {
            self.notice = Some((false, "Cannot start import worker. Try again.".into()));
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.task else {
            return;
        };
        match rx.try_recv() {
            Ok(batch) => {
                self.counts = Some(batch.apply(&mut self.items));
                self.preview = None;
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => {
                self.notice = Some((
                    false,
                    "Import interrupted. Retry the selected source.".into(),
                ))
            }
        }
        self.task = None;
    }

    fn list(&mut self, ui: &mut Ui, height: f32) {
        let mut picked = None;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("sources")
            .max_height(height)
            .auto_shrink([false, false]);
        let row = 23.;
        if std::mem::take(&mut self.reveal) {
            if let Ok(index) = self.files.binary_search(&self.selected) {
                let offset = index as f32 * (row + ui.spacing().item_spacing.y);
                area = area.vertical_scroll_offset((offset - height * 0.4).max(0.));
            }
        }
        area.show_rows(ui, row, self.files.len(), |ui, range| {
            for path in &self.files[range] {
                let item = &self.items[path];
                let active = self.selected == *path;
                let label = if item.error.is_some() {
                    RichText::new(format!("Failed   {path}")).color(GOLD)
                } else if item.pending() {
                    RichText::new(format!("Changed   {path}")).color(GOLD)
                } else {
                    RichText::new(path)
                };
                if ui
                    .add_sized(
                        [ui.available_width(), row],
                        egui::Button::new(label)
                            .frame(false)
                            .selected(active)
                            .truncate(),
                    )
                    .on_hover_text(path)
                    .clicked()
                {
                    picked = Some(path.clone());
                }
            }
        });
        if let Some(path) = picked {
            self.select(path);
            self.reveal = false;
        }
    }

    fn details(&mut self, ui: &mut Ui, root: &Path) {
        let Some(item) = self.items.get_mut(&self.selected) else {
            return;
        };
        let path = &self.selected;
        let idle = self.task.is_none();
        ui.vertical(|ui| {
            egui::ScrollArea::vertical()
                .id_salt(("artifact", path))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(path);
                        if path.to_ascii_lowercase().ends_with(".gltf") {
                            let mut animations = !item.skip_clips;
                            if ui
                                .add_enabled(
                                    idle,
                                    egui::Checkbox::new(&mut animations, "Include animations"),
                                )
                                .changed()
                            {
                                item.skip_clips = !animations;
                                self.notice = None;
                            }
                        }
                    });
                    if let Some(err) = &item.error {
                        ui.colored_label(GOLD, err);
                    }
                    if item.pending() {
                        ui.colored_label(
                            GOLD,
                            "Options changed. Import again to update the output.",
                        );
                    }
                    if let Some((ok, message)) = &self.notice {
                        ui.colored_label(if *ok { GREEN } else { GOLD }, message);
                    }
                    let Some(artifact) = &item.good else {
                        ui.colored_label(MUTED, "Not imported");
                        ui.label("Import to preview the output and inspect its inputs.");
                        return;
                    };
                    let current = !item.pending() && item.error.is_none();
                    if !current {
                        ui.strong("Last good preview");
                    }
                    let texture = self.preview.get_or_insert_with(|| {
                        ui.ctx().load_texture(
                            "import-preview",
                            artifact.image.clone(),
                            Default::default(),
                        )
                    });
                    let wide = ui.available_width() >= 690.;
                    ui.horizontal_top(|ui| {
                        ui.image((texture.id(), texture.size_vec2()));
                        ui.vertical(|ui| {
                            if wide {
                                ui.set_width(146.);
                            }
                            for value in &artifact.info {
                                ui.label(value);
                            }
                            ui.colored_label(MUTED, format!("{} bytes", artifact.bytes.len()));
                        });
                        if wide {
                            ui.vertical(|ui| inputs(ui, artifact));
                        }
                    });
                    if !wide {
                        inputs(ui, artifact);
                    }
                    ui.separator();
                    let ext = if path.to_ascii_lowercase().ends_with(".mat") {
                        "mat"
                    } else {
                        "glb"
                    };
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut item.destination)
                                .id_salt(("export-copy", path))
                                .desired_width((ui.available_width() - 118.).max(112.))
                                .hint_text(format!("New .{ext} path outside the project")),
                        );
                        if ui
                            .add_enabled(
                                idle && current && !item.destination.is_empty(),
                                egui::Button::new("Export Copy"),
                            )
                            .on_hover_text(
                                "Recheck inputs and create a new file without overwriting",
                            )
                            .clicked()
                        {
                            self.notice = Some(
                                match library::export(
                                    root,
                                    path,
                                    item,
                                    Path::new(&item.destination),
                                ) {
                                    Ok(()) => (true, format!("Created   {}", item.destination)),
                                    Err(message) => (false, message),
                                },
                            );
                        }
                    });
                });
        });
    }
}

fn inputs(ui: &mut Ui, artifact: &library::Artifact) {
    ui.strong("Inputs");
    for (path, digest) in &artifact.key.files {
        ui.add(egui::Label::new(format!("{}    {path}", &digest[..8])).truncate())
            .on_hover_text(format!("{path}\n{digest}"));
    }
}
