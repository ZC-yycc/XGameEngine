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
    scan: Option<Result<Vec<String>, &'static str>>,
    selected: usize,
    review: Option<Review>,
    usage: Option<Result<xgc_store::project::NativePluginUsage, &'static str>>,
    message: Option<String>,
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
    fn read(project: &ProjectSession, stem: Option<&str>, index: usize) -> Result<Self, String> {
        let registered = &project.manifest().native_plugins;
        let (declaration, mut file) = if let Some(stem) = stem {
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
        if stem.is_some() {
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
                format!("{} components", self.metadata.components.len()),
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
        if panel.scan.is_none() {
            panel.scan = Some(scan(project))
        }
        if ui
            .horizontal_wrapped(|ui| {
                ui.strong("Project plugins");
                ui.colored_label(
                    MUTED,
                    format!("{} registered", project.manifest().native_plugins.len()),
                );
                ui.button("Rescan")
                    .on_hover_text("Look for matching JSON and DLL files under Plugins")
                    .clicked()
            })
            .inner
        {
            *panel = Panel {
                scan: Some(scan(project)),
                ..Default::default()
            };
        }
        let pending = match panel.scan.as_ref().unwrap() {
            Ok(paths) => paths.as_slice(),
            Err(e) => {
                ui.colored_label(GOLD, *e);
                &[]
            }
        };
        let registered = &project.manifest().native_plugins;
        if registered.is_empty() && pending.is_empty() {
            ui.label(
                "Place the descriptor and library in the project's Plugins folder, then rescan.",
            );
            ui.colored_label(
                MUTED,
                "Use matching names, e.g. behaviors.json and behaviors.dll.",
            );
            return;
        }
        let before = panel.selected;
        let label = |i: usize| -> String {
            if let Some(stem) = pending.get(i) {
                format!("New   {stem}")
            } else {
                format!("Registered   {}", plugin_name(project, i - pending.len()))
            }
        };
        let mut commit = false;
        let mut check = false;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("native-pair")
                .width(212.)
                .selected_text(label(before))
                .show_ui(ui, |ui| {
                    for i in 0..pending.len() + registered.len() {
                        ui.selectable_value(&mut panel.selected, i, label(i));
                    }
                });
            if panel.selected != before {
                panel.usage = None;
                panel.review = None;
                panel.message = None;
            }
            let stem = pending.get(panel.selected);
            let index = panel.selected.saturating_sub(pending.len());
            if ui.button("Review Pair").clicked() {
                panel.usage = None;
                panel.message = None;
                panel.review = match Review::read(project, stem.map(String::as_str), index) {
                    Ok(review) => Some(review),
                    Err(message) => {
                        panel.message = Some(message);
                        None
                    }
                }
            }
            if stem.is_some() {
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
        if let Some(stem) = pending.get(panel.selected) {
            ui.colored_label(MUTED, format!("{stem}.json   +   {stem}.dll"));
        } else if self.play_trust.check(registered).is_err() {
            ui.colored_label(GOLD, "Execution blocked. Check startup grants before Play.");
        } else {
            ui.colored_label(GREEN, "Startup grants match the project declarations.");
        }
        if commit {
            let declaration = &panel.review.as_ref().unwrap().declaration;
            match project.register_native_plugin(declaration, &self.state.world.world_data()) {
                Ok(world) => {
                    self.state.world = world;
                    self.plugin_details = None;
                    self.play_trust = Default::default();
                    let paths = scan(project);
                    panel.selected = paths.as_ref().map_or(0, Vec::len)
                        + project.manifest().native_plugins.len()
                        - 1;
                    panel.scan = Some(paths);
                    panel.message = None;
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
            let index = panel.selected.saturating_sub(pending.len());
            self.show_plugin_usage(ui, index, check, editing);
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
