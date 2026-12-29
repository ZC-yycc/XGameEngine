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
        let actions = [
            (Binding::Material, Icon::Details, "Materials"),
            (Binding::Model, Icon::Cube, "Models"),
            (Binding::Script(None), Icon::Code, "Scripts"),
            (Binding::Audio, Icon::Sound, "Audio"),
        ];
        // 四个引用入口共用一个标题。按主题字宽预留按钮和间隔，给搜索提示保留完整空间。
        let types_width = 102.;
        let label = egui::RichText::new("References").color(MUTED);
        let heading = egui::WidgetText::from(label).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        );
        let reserved = types_width
            + heading.size().x
            + tool_width(ui, "Refresh")
            + tool_width(ui, "")
            + actions
                .iter()
                .map(|(_, _, name)| tool_width(ui, name))
                .sum::<f32>()
            + 9. * ui.spacing().item_spacing.x;
        // 与日志并排时，引用操作整组换行，保留搜索与关闭的完整命中区。
        let two_rows = self.source_visit.is_none() && ui.available_width() < reserved + 274.;
        let references = |ui: &mut egui::Ui, app: &mut EditorApp<'_>| {
            ui.label(heading.clone());
            for (slot, icon, title) in actions {
                let label = slot.label();
                if tool(ui, icon, title, BLUE, false)
                    .on_hover_text(format!("Find references to the selected {label} or list broken references if none is selected"))
                    .clicked()
                {
                    let path = app
                        .selected_asset
                        .as_ref()
                        .filter(|p| AssetKind::from_path(p) == slot.kind())
                        .cloned();
                    app.open_resources(slot, None, path);
                }
            }
            if app.windows.visible(super::windows::Tab::Assets) {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if tool(ui, Icon::Close, "", MUTED, false)
                    .on_hover_text("Collapse Content Browser")
                    .clicked()
                {
                    app.content_open = Some(false);
                }
            });
        };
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
            let reserved = if two_rows {
                types_width + tool_width(ui, "Refresh") + 3. * ui.spacing().item_spacing.x
            } else {
                reserved
            };
            ui.allocate_ui(
                egui::vec2((ui.available_width() - reserved).clamp(150., 320.), 27.),
                |ui| search(ui, &mut self.asset_query, "Search assets"),
            );
            egui::ComboBox::from_id_salt("kind")
                .width(types_width)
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
            if !two_rows {
                references(ui, self);
            }
        });
        if two_rows {
            ui.horizontal(|ui| references(ui, self));
        }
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
