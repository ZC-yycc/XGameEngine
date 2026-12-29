//! 点选资产不修改世界。拖放交给目标字段校验，预制体仍由工具栏实例化。

use eframe::egui;

use super::{theme::*, EditorApp};
use crate::resource_ops::Binding;
use crate::{assets_ops::MAX_ASSETS, AssetKind};

mod source;
pub(super) use source::SourceVisit;

#[cfg(test)]
mod tests;

impl EditorApp<'_> {
    pub(super) fn assets_panel(&mut self, ui: &mut egui::Ui) {
        if self.state.project_root().is_none() {
            return;
        }
        if self.assets.is_none() {
            self.refresh_assets();
        }
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            if self.source_visit.is_some() {
                self.source_header(ui);
                return;
            }
            icon(ui, Icon::Folder, GOLD);
            ui.strong("Assets");
            ui.separator();
            let total = self.assets.as_ref().map_or(0, Vec::len);
            let count = if total == MAX_ASSETS {
                format!("{total} (limit)")
            } else {
                total.to_string()
            };
            ui.colored_label(MUTED, count);
            ui.allocate_ui(
                egui::vec2((ui.available_width() - 598.).clamp(95., 320.), 27.),
                |ui| search(ui, &mut self.asset_query, "Search assets"),
            );
            egui::ComboBox::from_id_salt("kind")
                .selected_text(self.asset_kind.map_or("All types", AssetKind::label))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.asset_kind, None, "All types");
                    for kind in [
                        AssetKind::Prefab,
                        AssetKind::Model,
                        AssetKind::Material,
                        AssetKind::Texture,
                        AssetKind::Audio,
                        AssetKind::Script,
                        AssetKind::Other,
                    ] {
                        ui.selectable_value(&mut self.asset_kind, Some(kind), kind.label());
                    }
                });
            if tool(ui, Icon::Refresh, "Refresh", INK, false).clicked() {
                self.refresh_assets();
                self.reset_asset_renderer();
            }
            for (slot, icon) in [
                (Binding::Material, Icon::Details),
                (Binding::Model, Icon::Cube),
                (Binding::Script(None), Icon::Code),
                (Binding::Audio, Icon::Sound),
            ] {
                let label = slot.label();
                if tool(ui, icon, &format!("{label}引用"), BLUE, false)
                    .on_hover_text(format!("查看所选{label}的引用，未选{label}时列出异常引用"))
                    .clicked()
                {
                    let path = self
                        .selected_asset
                        .as_ref()
                        .filter(|p| AssetKind::from_path(p) == slot.kind())
                        .cloned();
                    self.open_resources(slot, None, path);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if tool(ui, Icon::Close, "", MUTED, false)
                    .on_hover_text("收起资源浏览器")
                    .clicked()
                {
                    self.content_open = Some(false);
                }
            });
        });
        let query = self.asset_query.trim().to_lowercase();
        let assets: Vec<_> = self
            .assets
            .iter()
            .flatten()
            .filter(|a| {
                if let Some(visit) = &self.source_visit {
                    return a.path == visit.path;
                }
                self.asset_kind.is_none_or(|k| k == a.kind)
                    && (query.is_empty() || a.path.to_lowercase().contains(&query))
            })
            .collect();
        if assets.is_empty() {
            ui.colored_label(MUTED, "No matching assets");
            return;
        }
        let width = ui.available_width() - 10.;
        let cols = ((width + 6.) / 112.).floor().max(1.) as usize;
        ui.spacing_mut().item_spacing = egui::vec2(6., 6.);
        egui::ScrollArea::vertical()
            .id_salt((
                "asset-scroll",
                self.source_visit.as_ref().map(|v| &v.path),
                self.asset_kind.map(AssetKind::label),
                &query,
            ))
            .auto_shrink([false, false])
            .show_rows(ui, 96., assets.len().div_ceil(cols), |ui, rows| {
                for row in rows {
                    ui.horizontal(|ui| {
                        for asset in assets.iter().skip(row * cols).take(cols) {
                            let selected = self.selected_asset.as_deref() == Some(&asset.path);
                            let (symbol, color) = match asset.kind {
                                AssetKind::Prefab => (Icon::Layers, BLUE),
                                AssetKind::Material => {
                                    (Icon::Material, egui::Color32::from_rgb(111, 201, 190))
                                }
                                AssetKind::Model => {
                                    (Icon::Cube, egui::Color32::from_rgb(113, 197, 234))
                                }
                                AssetKind::Audio => (Icon::Sound, GREEN),
                                AssetKind::Script => (Icon::Code, GOLD),
                                AssetKind::Texture => {
                                    (Icon::Image, egui::Color32::from_rgb(193, 146, 245))
                                }
                                AssetKind::Other => (Icon::File, MUTED),
                            };
                            let (_, r) =
                                ui.allocate_space(egui::vec2((width + 6.) / cols as f32 - 6., 96.));
                            let res = ui
                                .interact(
                                    r,
                                    ui.make_persistent_id(&asset.path),
                                    egui::Sense::click_and_drag(),
                                )
                                .on_hover_text(&asset.path);
                            if res.drag_started() && !self.state.is_playing() {
                                res.dnd_set_drag_payload((*asset).clone());
                            }
                            if res.dragged() && !self.state.is_playing() {
                                if let Some(pos) = ui.ctx().pointer_interact_pos() {
                                    let layer = egui::LayerId::new(egui::Order::Tooltip, res.id);
                                    let painter = ui.ctx().layer_painter(layer);
                                    let name = asset.path.rsplit('/').next().unwrap_or_default();
                                    let mut job = egui::text::LayoutJob::simple_singleline(
                                        name.into(),
                                        egui::FontId::proportional(13.),
                                        INK,
                                    );
                                    job.wrap = egui::text::TextWrapping::truncate_at_width(220.);
                                    let text = painter.layout_job(job);
                                    let at = pos + egui::vec2(15., 15.);
                                    painter.rect_filled(
                                        egui::Rect::from_min_size(at, text.size()).expand(5.),
                                        4.,
                                        ACTIVE,
                                    );
                                    painter.galley(at, text, INK);
                                }
                            }
                            let p = ui.painter();
                            p.rect_filled(
                                r,
                                4.,
                                if selected {
                                    ACTIVE
                                } else if res.hovered() {
                                    BORDER
                                } else {
                                    BAR
                                },
                            );
                            let mut top = r;
                            top.max.y -= 43.;
                            p.rect_filled(top, 3., FIELD);
                            glyph(
                                p,
                                egui::Rect::from_center_size(top.center(), egui::Vec2::splat(30.)),
                                symbol,
                                color,
                            );
                            p.line_segment(
                                [top.left_bottom(), top.right_bottom()],
                                egui::Stroke::new(2., color),
                            );
                            let name = asset.path.rsplit('/').next().unwrap_or(&asset.path);
                            let mut job = egui::text::LayoutJob::simple_singleline(
                                name.to_owned(),
                                egui::FontId::proportional(13.),
                                INK,
                            );
                            job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 12.);
                            p.galley(
                                top.left_bottom() + egui::vec2(6., 5.),
                                p.layout_job(job),
                                INK,
                            );
                            p.text(
                                r.left_bottom() + egui::vec2(6., -5.),
                                egui::Align2::LEFT_BOTTOM,
                                asset.kind.label(),
                                egui::FontId::proportional(11.),
                                if selected { INK } else { MUTED },
                            );
                            if res.clicked() {
                                self.source_visit = None;
                                self.selected_asset = Some(asset.path.clone());
                                if asset.kind == AssetKind::Prefab {
                                    self.prefab_path = asset.path.clone();
                                    self.prefab_open = true;
                                }
                                self.status = Some(asset.path.clone());
                            }
                        }
                    });
                }
            });
    }

    pub(super) fn refresh_assets(&mut self) {
        self.tree.refresh_sources();
        self.resources = None;
        self.material_snapshot = None;
        let assets = self.state.browser_assets();
        if self
            .selected_asset
            .as_ref()
            .is_some_and(|selected| !assets.iter().any(|asset| &asset.path == selected))
        {
            self.selected_asset = None;
        }
        self.assets = Some(assets);
    }
}
