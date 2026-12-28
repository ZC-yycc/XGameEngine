//! 项目资产浏览只回填预制体路径；选中条目不修改世界，不自动实例化。

use eframe::egui;

use super::{theme::*, EditorApp};
use crate::{assets_ops::MAX_ASSETS, AssetKind};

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
                egui::vec2((ui.available_width() - 350.).clamp(95., 320.), 27.),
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
                                    egui::Sense::click(),
                                )
                                .on_hover_text(&asset.path);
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

    fn refresh_assets(&mut self) {
        let assets = self.state.assets();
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
