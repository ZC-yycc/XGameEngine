//! 文件外链复用打包器的解析，场景字段复用资源反查。只在显式查看和重扫时读盘。
use super::{theme::*, windows::Tab, EditorApp, EditorState};
use crate::{
    resource_ops::{Binding, Library},
    AssetKind,
};
use eframe::egui::{self, Ui};
use std::{collections::BTreeSet, fs, path::Path};
use xgc_asset::authoring::visible_file;

#[derive(Default)]
pub(super) struct Panel {
    review: Option<Review>,
    back: Vec<String>,
    forward: Vec<String>,
}

struct Review {
    path: String,
    revision: u64,
    slot: Option<Binding>,
    inputs: BTreeSet<Link>,
    users: BTreeSet<Link>,
    issues: BTreeSet<String>,
    indexed: bool,
}

#[derive(Eq, PartialEq, Ord, PartialOrd)]
struct Link {
    path: String,
    detail: String,
    available: bool,
    navigate: bool,
}

fn slot_for(kind: AssetKind) -> Option<Binding> {
    match kind {
        AssetKind::Script => Some(Binding::Script(None)),
        AssetKind::Material => Some(Binding::Material),
        AssetKind::Model => Some(Binding::Model),
        AssetKind::Audio => Some(Binding::Audio),
        AssetKind::Animation => Some(Binding::Clip),
        _ => None,
    }
}

// 只读取清单里当前仍可见的模型描述和脚本，不读取外链内容，不根据文件名猜测路径。
fn links(root: &Path, path: &str, library: &Library) -> Result<Vec<String>, &'static str> {
    if !visible_file(root, path) {
        return Err("Source unavailable");
    }
    let bytes = fs::read(root.join(path)).map_err(|_| "Cannot read source")?;
    if path.to_ascii_lowercase().ends_with(".gltf") {
        return xgc_asset::gltf_external_paths(path, &bytes)
            .map_err(|_| "Invalid glTF document or external path");
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "Script is not UTF-8")?;
    Ok(xgc_asset::script_asset_references(text)
        .map(|p| {
            if AssetKind::from_path(&p) == AssetKind::Audio {
                if let Some(found) = library.resolve(Binding::Audio, &p) {
                    return found.to_owned();
                }
            }
            p
        })
        .collect())
}

const LIMITS: &str = "Dynamic Lua paths are unknown. A literal does not prove use.";
const SCOPE: &str = "Snapshot of indexed glTF files, Lua literals and supported component fields. Check other uses before removal.";

impl Review {
    fn scan(state: &EditorState, path: String) -> Option<Self> {
        let project = state.project.as_ref()?;
        let root = project.root();
        let scan = state.browser_assets();
        let files = &scan.files;
        let listed = |p: &str| files.binary_search_by(|f| f.path.as_str().cmp(p)).is_ok();
        let library = Library::collect(root, files, &project.manifest().search_paths);
        let indexed = listed(&path);
        let mut review = Self {
            slot: slot_for(AssetKind::from_path(&path)),
            path,
            revision: state.world().revision(),
            inputs: Default::default(),
            users: Default::default(),
            issues: Default::default(),
            indexed,
        };
        if let Some(dir) = scan.failed {
            review.issues.insert(format!("Incomplete scan   {dir}"));
        }
        if !indexed {
            review
                .issues
                .insert(format!("File no longer indexed   {}", review.path));
        }
        if let Some(slot) = review.slot.filter(|_| indexed) {
            if library.reference(&review.path).is_err() {
                review
                    .issues
                    .insert("Cannot verify asset identity. Check the metadata.".into());
            }
            let refs = state.resource_references(slot, &library, files);
            review.issues.extend(refs.errors.iter().cloned());
            for row in refs.rows(Some(&review.path)) {
                review.users.insert(Link {
                    path: row.source.clone(),
                    detail: format!(
                        "#{} {}    {}",
                        row.entity.raw(),
                        row.name,
                        row.slot.qualified()
                    ),
                    available: true,
                    navigate: row.prefab && listed(&row.source),
                });
            }
        }
        for file in files {
            let detail = match file.kind {
                AssetKind::Script => "Lua literal",
                AssetKind::Model if file.path.to_ascii_lowercase().ends_with(".gltf") => {
                    "glTF external file"
                }
                _ => continue,
            };
            let dependencies = match links(root, &file.path, &library) {
                Ok(list) => list,
                Err(error) => {
                    review.issues.insert(format!("{error}   {}", file.path));
                    continue;
                }
            };
            for other in dependencies {
                if other == review.path {
                    review.users.insert(Link {
                        path: file.path.clone(),
                        detail: detail.into(),
                        available: true,
                        navigate: true,
                    });
                }
                if file.path == review.path {
                    let available = visible_file(root, &other);
                    let navigate = available && listed(&other);
                    review.inputs.insert(Link {
                        path: other,
                        detail: if available && !navigate {
                            format!("{detail}   Outside indexed folders")
                        } else {
                            detail.into()
                        },
                        available,
                        navigate,
                    });
                }
            }
        }
        Some(review)
    }

    fn report(&self) -> String {
        let mut lines = vec![self.path.clone(), SCOPE.to_string(), LIMITS.to_string()];
        lines.extend(self.issues.iter().cloned());
        for (title, rows) in [("Used by", &self.users), ("Uses", &self.inputs)] {
            lines.push(format!("{title} {}", rows.len()));
            for row in rows {
                lines.push(format!("{}   {}", row.label(), row.detail));
            }
        }
        lines.join("\n")
    }
}

impl Link {
    fn label(&self) -> String {
        if self.available {
            self.path.clone()
        } else {
            format!("Missing   {}", self.path)
        }
    }
}

fn list(ui: &mut Ui, label: &str, rows: &BTreeSet<Link>, next: &mut Option<String>) {
    ui.strong(format!("{label} {}", rows.len()));
    for row in rows {
        if row.navigate {
            if ui
                .add_sized(
                    [ui.available_width(), 23.],
                    egui::Button::new(&row.path).truncate(),
                )
                .on_hover_text(&row.path)
                .clicked()
            {
                *next = Some(row.path.clone());
            }
        } else {
            let color = if row.available { INK } else { GOLD };
            ui.add(
                egui::Label::new(egui::RichText::new(row.label()).color(color))
                    .selectable(true)
                    .wrap(),
            );
        }
        ui.colored_label(MUTED, &row.detail);
        ui.separator();
    }
}

impl EditorApp<'_> {
    pub(super) fn inspect_dependencies(&mut self, path: String) {
        self.dependencies = Panel {
            review: Review::scan(&self.state, path),
            ..Default::default()
        };
        self.open_tab(Tab::Dependencies);
    }

    pub(super) fn show_dependencies(&mut self, ui: &mut Ui) {
        if self.state.is_playing() {
            ui.colored_label(GOLD, "Stop Play to inspect project dependencies.");
            return;
        }
        let selected = self.visible_asset().map(str::to_owned);
        let panel = &mut self.dependencies;
        if panel.review.is_none() {
            if let Some(path) = selected.clone() {
                panel.review = Review::scan(&self.state, path);
            }
        }
        let Some(review) = &panel.review else {
            ui.label("Select a file in Content Browser to inspect dependencies.");
            return;
        };
        let mut next = None;
        let mut rescan = false;
        let mut action = None;
        let mut history = false;
        let stale = review.revision != self.state.world().revision();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!panel.back.is_empty(), egui::Button::new("Back"))
                .clicked()
            {
                next = panel.back.pop();
                panel.forward.push(review.path.clone());
                history = true;
            }
            if ui
                .add_enabled(!panel.forward.is_empty(), egui::Button::new("Forward"))
                .clicked()
            {
                next = panel.forward.pop();
                panel.back.push(review.path.clone());
                history = true;
            }
            rescan = ui.button("Rescan").clicked();
            if let Some(path) = selected.filter(|p| *p != review.path) {
                if ui.button("Use Selection").on_hover_text(&path).clicked() {
                    next = Some(path);
                }
            }
            if let Some(slot) = review.slot.filter(|_| review.indexed) {
                if ui
                    .add_enabled(!stale, egui::Button::new("References"))
                    .clicked()
                {
                    action = Some((slot, review.path.clone()));
                }
            }
            if ui
                .add_enabled(!stale, egui::Button::new("Copy Report"))
                .clicked()
            {
                ui.ctx().copy_text(review.report());
            }
        });
        ui.add(
            egui::Label::new(egui::RichText::new(&review.path).strong())
                .selectable(true)
                .wrap(),
        );
        if stale {
            ui.colored_label(
                GOLD,
                "Scene changed. Rescan to check references or copy the report.",
            );
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(("links", &review.path))
            .show(ui, |ui| {
                for warning in &review.issues {
                    ui.colored_label(GOLD, warning);
                }
                if ui.available_width() >= 600. {
                    ui.columns(2, |cols| {
                        list(&mut cols[0], "Used by", &review.users, &mut next);
                        list(&mut cols[1], "Uses", &review.inputs, &mut next);
                    });
                } else {
                    list(ui, "Uses", &review.inputs, &mut next);
                    list(ui, "Used by", &review.users, &mut next);
                }
                ui.colored_label(MUTED, LIMITS);
                ui.colored_label(MUTED, SCOPE);
            });
        if let Some(path) = next.or_else(|| rescan.then(|| review.path.clone())) {
            if !history && path != review.path {
                if panel.back.len() >= 100 {
                    panel.back.remove(0);
                }
                panel.back.push(review.path.clone());
                panel.forward.clear();
            }
            panel.review = Review::scan(&self.state, path);
        } else if let Some((slot, path)) = action {
            if self.resource_ready() {
                self.refresh_assets();
                self.open_resources(slot, None, Some(path));
            }
        }
    }
}
