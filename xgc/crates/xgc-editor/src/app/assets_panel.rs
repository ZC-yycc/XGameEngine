//! 文件浏览、暂时定位和引用检查共用当前工程清单。只有拖放目标可以发起编辑。
use super::{theme::*, EditorApp};
use crate::{resource_ops::Binding, AssetEntry, AssetKind};
use eframe::egui::{self, vec2, Ui};
use std::collections::{BTreeSet, HashMap};

mod folders;
mod previews;
mod source;
mod tiles;
pub(super) use source::SourceVisit;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Browser {
    pub capture: bool,
    pub kinds: BTreeSet<AssetKind>,
    list: bool,
    folders: folders::Folders,
    labels: HashMap<String, String>,
    previews: previews::Previews,
    filter: Option<Filter>,
    rows: Vec<usize>,
    incomplete: bool,
    reveal: Option<String>,
    picked_in_filter: bool,
}

#[derive(PartialEq)]
struct Filter {
    query: String,
    folder: String,
    kinds: BTreeSet<AssetKind>,
    visit: Option<String>,
}

impl Browser {
    // 计数和虚拟列表共用同一批下标。只在筛选条件变化或换清单时遍历路径。
    fn update_rows(&mut self, files: &[AssetEntry], query: &str, visit: Option<&str>) {
        let key = Filter {
            query: query.to_owned(),
            folder: self.folders.current.clone(),
            kinds: self.kinds.clone(),
            visit: visit.map(str::to_owned),
        };
        if self.filter.as_ref() == Some(&key) {
            return;
        }
        self.rows.clear();
        if let Some(path) = visit {
            if let Ok(index) = files.binary_search_by(|f| f.path.as_str().cmp(path)) {
                self.rows.push(index);
            }
        } else {
            for (index, file) in files.iter().enumerate() {
                if self.matches(&file.path, file.kind, query) {
                    self.rows.push(index);
                }
            }
        }
        self.filter = Some(key);
    }

    pub(super) fn minimum_height(&self) -> f32 {
        // 导航栏与引用操作可能分成三行，仍保留一整行卡片和可操作的目录树。
        if self.folders.open {
            216.
        } else {
            140.
        }
    }

    fn matches(&self, path: &str, kind: AssetKind, query: &str) -> bool {
        self.folders.contains(path)
            && (self.kinds.is_empty() || self.kinds.contains(&kind))
            && (query.is_empty() || path.to_lowercase().contains(query))
    }

    fn filter(&mut self, ui: &mut Ui) {
        let label = match self.kinds.len() {
            0 => "All types".into(),
            1 => self.kinds.first().unwrap().label().to_owned(),
            n => format!("{n} types"),
        };
        ui.menu_button(label, |ui| {
            ui.set_min_width(130.);
            if ui.button("All types").clicked() {
                self.kinds.clear();
            }
            for kind in [
                AssetKind::Prefab,
                AssetKind::Model,
                AssetKind::Material,
                AssetKind::Texture,
                AssetKind::Audio,
                AssetKind::Script,
                AssetKind::Animation,
                AssetKind::Other,
            ] {
                let mut checked = self.kinds.contains(&kind);
                if ui.checkbox(&mut checked, kind.label()).changed() {
                    if checked {
                        self.kinds.insert(kind);
                    } else {
                        self.kinds.remove(&kind);
                    }
                }
            }
        });
    }
}

impl EditorApp<'_> {
    // 折叠状态只读上次展开或显式刷新的清单，不能为显示计数而扫描工程。
    pub(super) fn browser_count(&self, ui: &mut Ui) {
        let Some(files) = &self.assets else {
            ui.colored_label(MUTED, "Not indexed")
                .on_hover_text("Open Content Browser to index project assets");
            return;
        };
        let count = files.len();
        let noun = if count == 1 { "asset" } else { "assets" };
        let (color, label, hint) = if self.browser.incomplete {
            (
                GOLD,
                format!("{count} {noun} · Partial"),
                "Some folders were unavailable. Check access and refresh.",
            )
        } else {
            (
                MUTED,
                format!("{count} {noun}"),
                "Indexed assets before filtering. Refresh in Content Browser.",
            )
        };
        ui.colored_label(color, label).on_hover_text(hint);
    }

    pub(super) fn visible_asset(&self) -> Option<&str> {
        let path = self.selected_asset.as_deref()?;
        let visible = if let Some(visit) = &self.source_visit {
            visit.path == path
        } else {
            self.browser.matches(
                path,
                AssetKind::from_path(path),
                &self.asset_query.trim().to_lowercase(),
            )
        };
        visible.then_some(path)
    }

    fn asset_actions(&mut self, ui: &mut Ui) {
        ui.colored_label(MUTED, "References");
        for (slot, icon, title) in [
            (Binding::Material, Icon::Details, "Materials"),
            (Binding::Model, Icon::Cube, "Models"),
            (Binding::Script(None), Icon::Code, "Scripts"),
            (Binding::Audio, Icon::Sound, "Audio"),
            (Binding::Clip, Icon::Play, "Clips"),
        ] {
            let label = slot.label();
            let hint = format!(
                "Find uses of the selected {label}. With no visible match, list broken references."
            );
            if tool(ui, icon, title, BLUE, false)
                .on_hover_text(hint)
                .clicked()
            {
                let path = self
                    .visible_asset()
                    .filter(|p| AssetKind::from_path(p) == slot.kind())
                    .map(str::to_owned);
                self.open_resources(slot, None, path);
            }
        }
        if !self.windows.visible(super::windows::Tab::Assets) {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if tool(ui, Icon::Close, "", MUTED, false)
                    .on_hover_text("Collapse Content Browser")
                    .clicked()
                {
                    self.content_open = Some(false);
                }
            });
        }
    }

    fn browser_header(&mut self, ui: &mut Ui) -> egui::Rect {
        let width = ui.available_width();
        let one = width >= 1160.;
        let tight = width < 605.;
        let filters = !self.asset_query.is_empty() || !self.browser.kinds.is_empty();
        let mut counter = egui::Rect::NOTHING;
        ui.horizontal(|ui| {
            if tool(ui, Icon::Folder, "Folders", GOLD, self.browser.folders.open)
                .on_hover_text("Show the project folder tree and history")
                .clicked()
            {
                self.browser.folders.open ^= true;
                if !self.browser.folders.open {
                    self.browser.folders.visit("");
                }
            }
            if ui
                .button(if self.browser.list { "Grid" } else { "List" })
                .on_hover_text("Switch between file details and thumbnails")
                .clicked()
            {
                self.browser.list ^= true;
                self.browser.reveal = self.selected_asset.clone();
            }
            let available = ui.available_width();
            let reserved = if one {
                795.
            } else if tight {
                180.
            } else {
                278.
            };
            let size = (available - reserved - if filters { 48. } else { 0. }).clamp(138., 350.);
            ui.allocate_ui(vec2(size, 27.), |ui| {
                search(ui, &mut self.asset_query, "Search assets")
            });
            self.browser.filter(ui);
            if filters
                && ui
                    .button("Reset")
                    .on_hover_text("Clear search and all type filters")
                    .clicked()
            {
                self.asset_query.clear();
                self.browser.kinds.clear();
            }
            // 未在筛选结果中重新选择时，交给原滚动区逐像素恢复，不能将旧选择吸到行首。
            if filters
                && self.asset_query.is_empty()
                && self.browser.kinds.is_empty()
                && std::mem::take(&mut self.browser.picked_in_filter)
            {
                self.browser.reveal = self.selected_asset.clone();
            }
            if tool(ui, Icon::Refresh, "Refresh", INK, false).clicked() {
                self.refresh_assets();
                self.reset_asset_renderer();
            }
            if !tight {
                counter = ui.allocate_space(vec2(91., 24.)).1;
            }
            if one {
                self.asset_actions(ui);
            }
        });
        if !one {
            ui.horizontal(|ui| {
                if tight {
                    counter = ui.allocate_space(vec2(74., 24.)).1;
                }
                self.asset_actions(ui);
            });
        }
        if self.browser.folders.open {
            self.browser.folders.bar(ui, &mut self.status);
        }
        counter
    }

    pub(super) fn assets_panel(&mut self, ui: &mut Ui) {
        if self.state.project_root().is_none() {
            return;
        }
        if self.assets.is_none() {
            self.refresh_assets();
        }
        ui.set_min_width(ui.available_width());
        self.browser.previews.poll(ui.ctx());
        let counter = if self.source_visit.is_some() {
            ui.horizontal(|ui| self.source_header(ui));
            None
        } else {
            Some(self.browser_header(ui))
        };
        if self.source_visit.is_none() && self.browser.folders.open {
            egui::SidePanel::left(ui.id().with("browser-folders"))
                .frame(egui::Frame::none().fill(PANEL))
                .width_range(120.0..=(ui.available_width() * 0.45).max(130.))
                .default_width(176.)
                .show_inside(ui, |ui| self.browser.folders.tree(ui));
        }
        self.asset_files(ui, counter);
    }

    fn asset_files(&mut self, ui: &mut Ui, counter: Option<egui::Rect>) {
        let query = self.asset_query.trim().to_lowercase();
        let visit = self.source_visit.as_ref().map(|v| v.path.as_str());
        let files = self.assets.as_deref().unwrap_or_default();
        self.browser.update_rows(files, &query, visit);
        let matches = &self.browser.rows;
        if let Some(rect) = counter {
            let (mark, color, hint) = if self.browser.incomplete {
                (
                    "*",
                    GOLD,
                    "Partial index. Check directory access and refresh.",
                )
            } else {
                ("", MUTED, "Matching / indexed files")
            };
            let label = format!("{} / {}{mark}", matches.len(), files.len());
            ui.painter()
                .with_clip_rect(rect.intersect(ui.clip_rect()))
                .text(
                    rect.left_center(),
                    egui::Align2::LEFT_CENTER,
                    &label,
                    egui::FontId::proportional(12.),
                    color,
                );
            ui.interact(rect, ui.id().with("hits"), egui::Sense::hover())
                .on_hover_text(format!("{label}   {hint}"));
        }
        if matches.is_empty() {
            ui.colored_label(MUTED, "No matching assets");
            return;
        }
        let width = (ui.available_width() - 10.).max(80.);
        let list = self.browser.list && visit.is_none();
        let cols = if list {
            1
        } else {
            ((width + 6.) / 112.).floor().max(1.) as usize
        };
        let height = if list {
            33.
        } else {
            ui.available_height().clamp(63., 100.)
        };
        let size = vec2((width + 6.) / cols as f32 - 6., height);
        let gap = if list { 2. } else { 6. };
        ui.spacing_mut().item_spacing = vec2(6., gap);
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt((
                "asset-scroll",
                self.state.project_root(),
                visit,
                list,
                &self.browser.folders.current,
                &self.browser.kinds,
                &query,
            ))
            .auto_shrink([false, false]);
        if visit.is_none() {
            if let Some(path) = self.browser.reveal.take() {
                if let Ok(index) = matches.binary_search_by(|&i| files[i].path.cmp(&path)) {
                    scroll = scroll.vertical_scroll_offset((index / cols) as f32 * (height + gap));
                }
            }
        }
        let mut view = tiles::View {
            root: self.state.project_root().unwrap(),
            list,
            selected: self.selected_asset.as_deref(),
            labels: &self.browser.labels,
            previews: &mut self.browser.previews,
            playing: self.state.is_playing(),
            locating: visit.is_some(),
        };
        let mut action = None;
        scroll.show_rows(ui, height, matches.len().div_ceil(cols), |ui, rows| {
            for row in rows {
                ui.horizontal(|ui| {
                    for &index in matches.iter().skip(row * cols).take(cols) {
                        let asset = &files[index];
                        if let Some(op) = view.tile(ui, asset, size) {
                            action = Some((op, asset.clone()));
                        }
                    }
                });
            }
        });
        if let Some((pick, asset)) = action {
            if matches!(pick, tiles::Pick::Drag) {
                self.begin_placement(asset.path, true);
                return;
            }
            self.placement = None;
            self.source_visit = None;
            self.browser.picked_in_filter =
                !self.asset_query.is_empty() || !self.browser.kinds.is_empty();
            self.selected_asset = Some(asset.path.clone());
            match pick {
                tiles::Pick::Place => {
                    self.begin_placement(asset.path, false);
                    return;
                }
                tiles::Pick::Precise => {
                    self.open_precise(Some(asset.path));
                    return;
                }
                tiles::Pick::Import => {
                    self.open_import(asset.path);
                    return;
                }
                tiles::Pick::Dependencies => {
                    self.inspect_dependencies(asset.path);
                    return;
                }
                tiles::Pick::ShowFolder => {
                    self.browser.folders.open = true;
                    self.browser.folders.visit(folders::parent(&asset.path));
                    self.asset_query.clear();
                    self.browser.kinds.clear();
                    self.browser.picked_in_filter = false;
                    self.browser.reveal = Some(asset.path.clone());
                }
                tiles::Pick::Select if asset.kind == AssetKind::Prefab && !self.precise_open() => {
                    self.precise.select(&asset.path);
                }
                tiles::Pick::Select | tiles::Pick::Drag => {}
            }
            self.status = Some(asset.path);
        }
    }

    pub(super) fn refresh_assets(&mut self) {
        self.placement = None;
        self.precise.clear_preview();
        let scan = self.state.browser_assets();
        let incomplete = scan.failed.is_some();
        if let Some(dir) = scan.failed {
            self.status = Some(format!(
                "Cannot refresh {dir}. Check directory access and retry."
            ));
            if self.assets.is_some() {
                return;
            }
        }
        self.tree.refresh_sources();
        self.resources = None;
        self.material_snapshot = None;
        if self
            .selected_asset
            .as_ref()
            .is_some_and(|p| !scan.files.iter().any(|a| &a.path == p))
        {
            self.selected_asset = None;
        }
        let file = self
            .tools_path
            .as_ref()
            .zip(self.state.project.as_ref())
            .map(|(path, project)| {
                path.with_file_name(format!("favorites-{}.json", project.manifest().game_id))
            });
        self.browser.folders.refresh(scan.folders, file);
        self.browser.labels = tiles::distinguish(&scan.files);
        self.browser.previews = previews::Previews::new(self.browser.capture);
        self.browser.filter = None;
        self.browser.incomplete = incomplete;
        self.assets = Some(scan.files);
    }
}
