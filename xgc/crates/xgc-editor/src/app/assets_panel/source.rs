//! 定位时重新解析来源，不按文件名猜测。临时展示只影响资源浏览器，不接管放置工具。
use super::{egui, tool, AssetKind, EditorApp, Icon, INK};
use xgc_base::EntityId;

pub(in crate::app) struct SourceVisit {
    location: crate::app::windows::SourceReturn,
    selected: Option<String>,
    content: Option<bool>,
    diagnostics: bool,
    pub(super) path: String,
}

impl EditorApp<'_> {
    pub(in crate::app) fn locate_prefab(&mut self, id: EntityId) {
        // 再次定位时来源可能已被删除。先退出旧定位并核对清单，失败时不留下过期卡片。
        self.leave_source();
        self.refresh_assets();
        let path = match self.tree.instances.resolve_source(&self.state, id) {
            Err(err) => {
                self.status = Some(format!("Prefab source unavailable. {err}"));
                return;
            }
            Ok(path) => path,
        };
        if !self
            .assets
            .iter()
            .flatten()
            .any(|entry| entry.kind == AssetKind::Prefab && entry.path == path)
        {
            self.status = Some(format!("Source not in the asset list  {path}"));
            return;
        }
        self.visit_source(path);
    }

    pub(in crate::app) fn visit_source(&mut self, path: String) {
        self.source_visit = Some(SourceVisit {
            location: self.windows.source_return(),
            selected: self.selected_asset.take(),
            content: self.content_open,
            diagnostics: self.diagnostics.open,
            path: path.clone(),
        });
        self.selected_asset = Some(path);
        use crate::app::windows::Tab;
        if self.windows.docked(Tab::Assets) {
            self.open_tab(Tab::Assets);
        } else {
            self.windows.hide_bottom();
            self.content_open = Some(true);
            if self.windows.home(Tab::Log) {
                self.diagnostics.open = false;
            }
        }
        self.status = None;
    }

    pub(in crate::app) fn leave_source(&mut self) {
        if let Some(visit) = self.source_visit.take() {
            self.windows.return_from_source(visit.location);
            self.selected_asset = visit
                .selected
                .filter(|path| self.assets.iter().flatten().any(|a| a.path == *path));
            self.content_open = visit.content;
            self.diagnostics.open = visit.diagnostics;
        }
    }

    pub(super) fn source_header(&mut self, ui: &mut egui::Ui) {
        let Some(visit) = &self.source_visit else {
            return;
        };
        let path = &visit.path;
        let back = tool(ui, Icon::Undo, "Back to Assets", INK, false).clicked();
        if ui.button("Copy Path").clicked() {
            ui.ctx().copy_text(path.clone());
        }
        ui.separator();
        ui.add(egui::Label::new(path).truncate())
            .on_hover_text(path);
        if back {
            self.leave_source();
            ui.ctx().request_repaint();
        }
    }
}
