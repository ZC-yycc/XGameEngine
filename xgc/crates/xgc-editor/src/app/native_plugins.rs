//! 枚举只读项目目录。用户可在登记前检查静态描述，提交时始终重新验证同一份字节。
mod usage;
use super::{diagnostics::Inspection, theme::*, EditorApp};
use crate::play_log::plugins::{file_failure, plugin_name};
use eframe::egui::{self, Ui};
use std::fs;
use xgc_base::plugin_metadata::{parse_plugin_metadata, PluginMetadata};
use xgc_reflect::ComponentId;
use xgc_store::{NativePluginDeclaration, ProjectSession};

#[derive(Default)]
pub(super) struct Panel {
    choices: Option<Vec<Pair>>,
    scan_error: Option<&'static str>,
    selected: Option<Pair>,
    review: Option<Review>,
    usage: Option<Result<xgc_store::project::NativePluginUsage, &'static str>>,
    message: Option<String>,
}
// 目录次序不是插件身份。未登记的同名文件和清单内已登记项也不能互相代替。
#[derive(Clone, PartialEq, Eq)]
enum Pair {
    New(String),
    Registered(String),
}

impl Pair {
    fn index(&self, project: &ProjectSession) -> Option<usize> {
        let Self::Registered(metadata) = self else {
            return None;
        };
        project
            .manifest()
            .native_plugins
            .iter()
            .position(|d| &d.metadata == metadata)
    }

    fn label(&self, project: &ProjectSession) -> String {
        match self {
            Self::New(stem) => format!("New   {stem}"),
            Self::Registered(metadata) => {
                let name = self
                    .index(project)
                    .map_or(metadata.as_str(), |i| plugin_name(project, i));
                format!("Registered   {name}")
            }
        }
    }
}

impl Panel {
    pub(super) fn reopen(&mut self) {
        self.choices = None;
    }

    fn refresh(&mut self, project: &ProjectSession, keep_review: bool) {
        let mut choices = Vec::new();
        self.scan_error = match scan(project) {
            Ok(paths) => {
                choices.extend(paths.into_iter().map(Pair::New));
                None
            }
            Err(e) => Some(e),
        };
        choices.extend(
            project
                .manifest()
                .native_plugins
                .iter()
                .map(|d| Pair::Registered(d.metadata.clone())),
        );
        if self.selected.is_none() && self.scan_error.is_none() && choices.len() == 1 {
            self.selected = choices.first().cloned();
        }
        self.usage = None;
        self.message = None;
        let previous = self.review.take();
        if let Some(target) = self.selected.as_ref() {
            if !choices.contains(target) {
                let missing = target.label(project);
                self.message = Some(format!(
                    "{missing} is unavailable. Restore it and rescan, or select another plugin."
                ));
            } else if let Some(old) = previous.filter(|_| keep_review) {
                // 窗口找回时只沿用同一份描述和库的评审状态，宿主检查重新读取。
                match Review::read(project, target) {
                    Ok(mut current) if current.declaration == old.declaration => {
                        current.host_visible = old.host_visible;
                        self.review = Some(current);
                    }
                    Ok(_) => self.message = Some("Files changed. Review the pair again.".into()),
                    Err(e) => self.message = Some(e),
                }
            }
        }
        self.choices = Some(choices);
    }
}

struct Review {
    declaration: NativePluginDeclaration,
    metadata: PluginMetadata,
    host: Inspection,
    host_visible: bool,
}

fn scan(project: &ProjectSession) -> Result<Vec<String>, &'static str> {
    let unavailable = "Cannot read Plugins. Check folder access and rescan.";
    let root = project.root().canonicalize().map_err(|_| unavailable)?;
    let folder = root.join("Plugins");
    if !folder.try_exists().map_err(|_| unavailable)? {
        return Ok(vec![]);
    }
    let folder = folder.canonicalize().map_err(|_| unavailable)?;
    if !folder.starts_with(&root) {
        return Err("Plugins must be inside the project.");
    }
    let mut paths = vec![];
    for item in fs::read_dir(folder).map_err(|_| unavailable)? {
        let item = item.map_err(|_| unavailable)?;
        if !item.file_type().map_err(|_| unavailable)?.is_file() {
            continue;
        }
        let path = item.path();
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|v| v.to_str()) else {
            continue;
        };
        let name = format!("Plugins/{stem}");
        let metadata = format!("{name}.json");
        if !project
            .manifest()
            .native_plugins
            .iter()
            .any(|d| d.metadata.eq_ignore_ascii_case(&metadata))
        {
            paths.push(name);
        }
    }
    paths.sort();
    Ok(paths)
}

impl Review {
    fn read(project: &ProjectSession, pair: &Pair) -> Result<Self, String> {
        let registered = &project.manifest().native_plugins;
        let (declaration, mut file) = if let Pair::New(stem) = pair {
            let metadata = format!("{stem}.json");
            let library = format!("{stem}.dll");
            project
                .review_native_pair(&metadata, &library)
                .map_err(|e| {
                    let detail = e.to_string();
                    if detail.contains(&format!("（{library}）")) {
                        "Library missing or unavailable.".to_owned()
                    } else if detail.contains(&format!("（{metadata}）")) {
                        "Descriptor unavailable. Check access and the 64 KiB limit.".to_owned()
                    } else {
                        file_failure(project, &detail)
                    }
                })?
        } else {
            let index = pair
                .index(project)
                .ok_or("Select a registered plugin first.")?;
            let mut files = project
                .native_plugin_files()
                .map_err(|e| file_failure(project, &e.to_string()))?;
            (registered[index].clone(), files.swap_remove(index))
        };
        let metadata = parse_plugin_metadata(file.metadata_bytes()).map_err(|_| {
            format!(
                "Invalid descriptor. Check fields, ranges and callbacks in {}.",
                declaration.metadata
            )
        })?;
        if matches!(pair, Pair::New(_)) {
            for i in 0..registered.len() {
                if plugin_name(project, i) == metadata.plugin_id {
                    return Err(format!(
                        "Plugin ID {} is already registered.",
                        metadata.plugin_id
                    ));
                }
            }
            let registry = project.project_components().registry();
            for c in &metadata.components {
                if let Some(other) = registry.get(ComponentId(c.id)) {
                    return Err(format!("Component ID {} belongs to {}.", c.id, other.name));
                }
                if let Some(other) = registry.by_name(&c.name) {
                    return Err(format!(
                        "Component name {} belongs to ID {}.",
                        c.name, other.id
                    ));
                }
            }
        }
        Ok(Self {
            declaration,
            metadata,
            host: Inspection::read(&mut file),
            host_visible: false,
        })
    }

    fn components(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(&self.metadata.plugin_id);
            ui.colored_label(
                MUTED,
                format!("Components   {}", self.metadata.components.len()),
            );
        });
        for c in &self.metadata.components {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(BLUE, &c.name);
                ui.colored_label(MUTED, format!("#{}", c.id));
                ui.label(&c.summary);
            });
            for f in &c.fields {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(10.);
                    ui.label(&f.name);
                    ui.strong(format!("{} {}", f.default, f.unit.as_deref().unwrap_or("")));
                    if let Some([lo, hi]) = f.range {
                        ui.colored_label(MUTED, format!("[{lo}, {hi}]"));
                    }
                    ui.label(&f.doc);
                });
            }
        }
    }
    fn files(&self, ui: &mut Ui) {
        let d = &self.declaration;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Files");
            if ui.button("Copy Checksums").clicked() {
                ui.ctx().copy_text(format!(
                    "{}  {}\n{}  {}",
                    d.metadata_sha256, d.metadata, d.library_sha256, d.library
                ))
            }
        });
        for (name, hash) in [
            (&d.metadata, &d.metadata_sha256),
            (&d.library, &d.library_sha256),
        ] {
            ui.label(name);
            ui.colored_label(MUTED, hash);
        }
        ui.strong("Direct imports");
        ui.label(self.host.names());
        ui.colored_label(
            MUTED,
            "Static names only. Dependencies have not been loaded.",
        );
    }
}

impl EditorApp<'_> {
    pub(super) fn show_plugins(&mut self, ui: &mut Ui) {
        let editing = !self.state.is_playing() && !self.windows.exporting();
        let Some(project) = self.state.project.as_mut() else {
            return;
        };
        let panel = &mut self.windows.plugins;
        if panel.choices.is_none() {
            panel.refresh(project, true);
        }
        let registered = &project.manifest().native_plugins;
        if ui
            .horizontal_wrapped(|ui| {
                ui.strong("Project plugins");
                ui.colored_label(MUTED, format!("{} registered", registered.len()));
                ui.button("Rescan")
                    .on_hover_text("Refresh the list and clear file and usage checks")
                    .clicked()
            })
            .inner
        {
            panel.refresh(project, false);
        }
        if let Some(err) = panel.scan_error {
            ui.colored_label(GOLD, err);
        }
        let choices = panel.choices.as_deref().unwrap_or_default();
        if choices.is_empty() {
            if let Some(message) = &panel.message {
                ui.colored_label(GOLD, message);
            }
            ui.label(
                "Place the descriptor and library in the project's Plugins folder, then rescan.",
            );
            ui.colored_label(
                MUTED,
                "Use matching names, e.g. behaviors.json and behaviors.dll.",
            );
            return;
        }
        let mut commit = false;
        let mut check = false;
        ui.horizontal_wrapped(|ui| {
            let label = panel
                .selected
                .as_ref()
                .filter(|current| choices.contains(current))
                .map_or_else(|| "Select a plugin".to_owned(), |item| item.label(project));
            egui::ComboBox::from_id_salt("native-pair")
                .width(212.)
                .truncate()
                .selected_text(&label)
                .show_ui(ui, |ui| {
                    for item in choices {
                        if ui
                            .selectable_value(
                                &mut panel.selected,
                                Some(item.clone()),
                                item.label(project),
                            )
                            .changed()
                        {
                            panel.usage = None;
                            panel.review = None;
                            panel.message = None;
                        }
                    }
                })
                .response
                .on_hover_text(label);
            let Some(pair) = panel.selected.as_ref().filter(|p| choices.contains(p)) else {
                return;
            };
            if ui.button("Review Pair").clicked() {
                panel.usage = None;
                panel.message = None;
                panel.review = match Review::read(project, pair) {
                    Ok(review) => Some(review),
                    Err(message) => {
                        panel.message = Some(message);
                        None
                    }
                }
            }
            if matches!(pair, Pair::New(_)) {
                commit = ui
                    .add_enabled(
                        editing && panel.review.is_some(),
                        egui::Button::new("Register Plugin"),
                    )
                    .on_disabled_hover_text("Review the files first and stop Play or export.")
                    .on_hover_text("Update project.xgc only. This does not authorize execution.")
                    .clicked();
            } else {
                check = ui
                    .button("Check Usage")
                    .on_hover_text(
                        "Check scenes, prefabs, draft, history and clipboard before unregistering.",
                    )
                    .clicked();
            }
        });
        if let Some(message) = &panel.message {
            ui.colored_label(GOLD, message);
        }
        let Some(pair) = panel.selected.as_ref().filter(|p| choices.contains(p)) else {
            if panel.message.is_none() {
                ui.label("Select the files you want to review.");
            }
            return;
        };
        if let Pair::New(stem) = pair {
            ui.colored_label(MUTED, format!("{stem}.json   +   {stem}.dll"));
        } else if let Some(index) = pair.index(project) {
            let item = &registered[index];
            ui.colored_label(MUTED, format!("{}   +   {}", item.metadata, item.library));
            if self.play_trust.check(registered).is_err() {
                ui.colored_label(GOLD, "Execution blocked. Check startup grants before Play.");
            } else {
                ui.colored_label(GREEN, "Startup grants match the project declarations.");
            }
        }
        if commit {
            let declaration = &panel.review.as_ref().unwrap().declaration;
            match project.register_native_plugin(declaration, &self.state.world.world_data()) {
                Ok(world) => {
                    self.state.world = world;
                    self.plugin_details = None;
                    self.play_trust = Default::default();
                    panel.selected = Some(Pair::Registered(declaration.metadata.clone()));
                    panel.refresh(project, true);
                    self.status =
                        Some("Plugin registered. No execution permission granted.".into());
                }
                Err(_) => {
                    panel.review = None;
                    panel.message = Some(
                        "Registration failed. Recheck the files and project, then review again."
                            .into(),
                    );
                }
            }
            ui.ctx().request_repaint();
            return;
        }
        ui.separator();
        if check || panel.usage.is_some() {
            if let Some(index) = pair.index(project) {
                self.show_plugin_usage(ui, index, check, editing);
            }
            return;
        }
        let Some(review) = &mut panel.review else {
            ui.label("Review component defaults and file checksums without loading code.");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut review.host_visible, false, "Components");
            ui.selectable_value(&mut review.host_visible, true, "Host Check");
            if review.host_visible && ui.button("Copy Host Report").clicked() {
                let d = &review.declaration;
                ui.ctx().copy_text(format!(
                    "{}   {}\n{}   {}\n{}",
                    d.library,
                    d.library_sha256,
                    d.metadata,
                    d.metadata_sha256,
                    review.host.summary()
                ));
            }
        });
        if review.host_visible {
            egui::ScrollArea::vertical()
                .id_salt("plugin-host")
                .show(ui, |ui| review.host.show(ui));
            return;
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            if ui.available_width() >= 920. {
                ui.columns(2, |columns| {
                    review.components(&mut columns[0]);
                    review.files(&mut columns[1]);
                });
            } else {
                review.components(ui);
                ui.separator();
                review.files(ui);
            }
        });
    }
}
