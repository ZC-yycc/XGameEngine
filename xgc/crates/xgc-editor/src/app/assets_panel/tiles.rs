//! 列表与卡片共用按路径命中的点击、拖动和上下文菜单。缩略图只占内容区。
use super::{
    folders::parent,
    previews::{Previews, Tile},
    *,
};
use egui::{pos2, vec2, Color32, FontId, Rect, Ui};
use std::{collections::HashMap, path::Path};

/// 在完整清单上比较后缀，不能因为搜索暂时排除了另一项就隐藏消歧信息。
pub(super) fn distinguish(files: &[AssetEntry]) -> HashMap<String, String> {
    fn suffixes(path: &str) -> impl Iterator<Item = &str> {
        path.rmatch_indices('/')
            .map(|(i, _)| &path[i + 1..])
            .chain([path])
    }
    let mut counts = HashMap::new();
    for file in files {
        for suffix in suffixes(&file.path) {
            *counts.entry(suffix).or_insert(0usize) += 1;
        }
    }
    let mut labels = HashMap::new();
    for file in files {
        let mut parts = suffixes(&file.path);
        if counts[parts.next().unwrap()] < 2 {
            continue;
        }
        let tag = parts.find(|p| counts[p] == 1).map_or_else(
            || format!("./{}", parent(&file.path)),
            |p| parent(p).to_string(),
        );
        labels.insert(file.path.clone(), tag);
    }
    labels
}

fn symbol(kind: AssetKind) -> (Icon, Color32) {
    match kind {
        AssetKind::Prefab => (Icon::Layers, BLUE),
        AssetKind::Material => (Icon::Material, Color32::from_rgb(111, 201, 190)),
        AssetKind::Model => (Icon::Cube, Color32::from_rgb(113, 197, 234)),
        AssetKind::Animation => (Icon::Play, BLUE),
        AssetKind::Audio => (Icon::Sound, GREEN),
        AssetKind::Script => (Icon::Code, GOLD),
        AssetKind::Texture => (Icon::Image, Color32::from_rgb(193, 146, 245)),
        AssetKind::Other => (Icon::File, MUTED),
    }
}

fn caption(p: &egui::Painter, rect: Rect, text: &str, size: f32, color: Color32) {
    if rect.width() < 4. {
        return;
    }
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.into(), FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let text = p.layout_job(job);
    let pos = pos2(rect.left(), rect.center().y - text.size().y / 2.);
    p.galley(pos, text, color);
}

fn preview(p: &egui::Painter, area: Rect, kind: AssetKind, tile: Option<&Tile>) {
    let (icon, color) = symbol(kind);
    p.rect_filled(area, 3., FIELD);
    let space = area.shrink(2.);
    match tile {
        Some(Tile::Image(texture)) => {
            let size = texture.size_vec2();
            let scale = (space.width() / size.x).min(space.height() / size.y);
            p.image(
                texture.id(),
                Rect::from_center_size(area.center(), size * scale),
                Rect::from_min_max(egui::Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        Some(Tile::Color([r, g, b, a])) => {
            let swatch = Rect::from_center_size(
                area.center(),
                vec2(space.width().min(space.height() * 1.6), space.height()),
            )
            .shrink(1.);
            p.rect_filled(
                swatch,
                3.,
                egui::Rgba::from_rgba_unmultiplied(*r, *g, *b, *a),
            );
        }
        _ => {
            let side = space.height().min(30.);
            glyph(
                p,
                Rect::from_center_size(area.center(), egui::Vec2::splat(side)),
                icon,
                color,
            );
        }
    }
}

pub(super) struct View<'a> {
    pub root: &'a Path,
    pub list: bool,
    pub selected: Option<&'a str>,
    pub labels: &'a HashMap<String, String>,
    pub previews: &'a mut Previews,
    pub playing: bool,
    pub locating: bool,
}

pub(super) enum Pick {
    Select,
    ShowFolder,
    Dependencies,
    Import,
    Place,
    Precise,
    Drag,
}

impl View<'_> {
    pub fn tile(&mut self, ui: &mut Ui, asset: &AssetEntry, size: egui::Vec2) -> Option<Pick> {
        let path = asset.path.as_str();
        let name = path.rsplit('/').next().unwrap_or(path);
        let selected = self.selected == Some(path);
        let (_, rect) = ui.allocate_space(size);
        if !ui.is_rect_visible(rect) {
            return None;
        }
        let response = ui.interact(
            rect,
            ui.make_persistent_id(path),
            egui::Sense::click_and_drag(),
        );
        let tile = self.previews.visible(ui.ctx(), self.root, asset);
        let error = match tile {
            Some(Tile::Error(e)) => Some(e),
            _ => None,
        };
        let p = ui.painter_at(rect);
        let shade = if selected {
            ACTIVE
        } else if response.hovered() {
            BORDER
        } else {
            BAR
        };
        p.rect_filled(rect, 4., shade);
        let hint = if selected { INK } else { MUTED };
        let (sub, color) = if error.is_some() {
            ("Preview failed", GOLD)
        } else if self.list {
            (parent(path), hint)
        } else if let Some(label) = self.labels.get(path) {
            (label.as_str(), hint)
        } else {
            (asset.kind.label(), hint)
        };
        let place = asset.kind == AssetKind::Prefab && !self.playing && !self.locating;
        if self.list {
            let pic = Rect::from_min_size(
                rect.min,
                vec2(if place && selected { 96. } else { 48. }, size.y),
            );
            preview(&p, pic, asset.kind, tile);
            let body = Rect::from_min_max(pic.right_top() + vec2(8., 0.), rect.max - vec2(6., 0.));
            let x = body.left() + (body.width() * 0.43).min(310.);
            caption(
                &p,
                Rect::from_min_max(body.min, pos2(x - 8., body.bottom())),
                name,
                13.,
                INK,
            );
            caption(
                &p,
                Rect::from_min_max(pos2(x, body.top()), body.max),
                sub,
                12.,
                color,
            );
        } else {
            let mut pic = rect;
            pic.max.y -= 40.;
            preview(&p, pic, asset.kind, tile);
            p.line_segment(
                [pic.left_bottom(), pic.right_bottom()],
                egui::Stroke::new(2., symbol(asset.kind).1),
            );
            let line =
                |y| Rect::from_min_size(pic.left_bottom() + vec2(6., y), vec2(size.x - 12., 18.));
            caption(&p, line(3.), name, 13., INK);
            caption(&p, line(20.), sub, 12., color);
        }
        if selected || response.has_focus() {
            p.rect_stroke(rect, 4., egui::Stroke::new(1.5, BLUE));
        }
        let response = response.on_hover_ui(|ui| {
            ui.label(path);
            if let Some(reason) = error {
                ui.colored_label(GOLD, reason);
            }
            if let Some(Tile::Color([r, g, b, a])) = tile {
                ui.label(format!(
                    "Base color    {r:.2}    {g:.2}    {b:.2}    {a:.2}"
                ));
            }
        });
        if response.drag_started_by(egui::PointerButton::Primary) && !self.playing {
            response.dnd_set_drag_payload(asset.clone());
            if asset.kind == AssetKind::Prefab && !self.locating {
                return Some(Pick::Drag);
            }
        }
        if response.dragged() && !self.playing && asset.kind != AssetKind::Prefab {
            if let Some(pos) = ui.ctx().pointer_interact_pos() {
                let p = ui
                    .ctx()
                    .layer_painter(egui::LayerId::new(egui::Order::Tooltip, response.id));
                let rect = Rect::from_min_size(pos + vec2(15., 15.), vec2(260., 24.));
                p.rect_filled(rect, 4., ACTIVE);
                caption(&p, rect.shrink(4.), path, 13., INK);
            }
        }
        let mut pick = response.clicked().then_some(Pick::Select);
        if place && selected {
            let center = if self.list {
                rect.left_center() + vec2(48., 0.)
            } else {
                pos2(rect.center().x, rect.top() + (size.y - 40.) * 0.5)
            };
            let button = Rect::from_center_size(center, vec2(94., 23.));
            p.rect_filled(
                Rect::from_min_max(
                    rect.min,
                    if self.list {
                        rect.left_bottom() + vec2(96., 0.)
                    } else {
                        rect.right_bottom() - vec2(0., 40.)
                    },
                ),
                3.,
                FIELD,
            );
            // 卡片已经分配整行中的位置。覆盖按钮独立布局，不能把下一项起点退回到按钮右边。
            for (offset, width, label, action, hint) in [
                (
                    0.,
                    50.,
                    "Place",
                    Pick::Place,
                    "Place in Scene or drag the file into Scene",
                ),
                (
                    53.,
                    41.,
                    "XYZ",
                    Pick::Precise,
                    "Set the exact world position of the root",
                ),
            ] {
                let mut overlay = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt((response.id, label))
                        .max_rect(Rect::from_min_size(
                            button.min + vec2(offset, 0.),
                            vec2(width, button.height()),
                        ))
                        .layout(egui::Layout::centered_and_justified(
                            egui::Direction::TopDown,
                        )),
                );
                if overlay
                    .add(egui::Button::new(label).fill(if label == "Place" {
                        ACTIVE
                    } else {
                        BORDER
                    }))
                    .on_hover_text(hint)
                    .clicked()
                {
                    pick = Some(action);
                }
            }
        }
        response.context_menu(|ui| {
            if place && ui.button("Place in Scene").clicked() {
                pick = Some(Pick::Place);
                ui.close_menu();
            }
            if place && ui.button("Place at Coordinates").clicked() {
                pick = Some(Pick::Precise);
                ui.close_menu();
            }
            if !self.playing && !self.locating && ui.button("Dependencies").clicked() {
                pick = Some(Pick::Dependencies);
                ui.close_menu();
            }
            if !self.playing
                && !self.locating
                && matches!(asset.kind, AssetKind::Model | AssetKind::Material)
                && ui.button("Asset Import").clicked()
            {
                pick = Some(Pick::Import);
                ui.close_menu();
            }
            if ui.button("Copy Path").clicked() {
                ui.ctx().copy_text(path.into());
                ui.close_menu();
            }
            if !self.locating && ui.button("Show Folder").clicked() {
                pick = Some(Pick::ShowFolder);
                ui.close_menu();
            }
        });
        pick
    }
}
