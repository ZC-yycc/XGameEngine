//! 树缓存实体 ID 和展开状态，显示时按当前世界重取句柄。
use super::{theme::*, EditorApp, EntityId, MeshRenderer};
use eframe::egui::{self, pos2, vec2};
use std::collections::{HashMap, HashSet};
use xgc_world::{Camera, Name, Parent, PrefabInstance, UiElement, World};

#[derive(Default)]
pub(super) struct Tree {
    stamp: Option<(u64, Option<u64>)>,
    rows: Vec<(EntityId, usize, bool)>,
    collapsed: HashSet<EntityId>,
    visible: Vec<usize>,
}

impl Tree {
    fn refresh(&mut self, state: &super::EditorState) {
        let world = state.world();
        let stamp = (world.hierarchy_epoch(), state.play_scene_generation());
        if self.stamp != Some(stamp) {
            self.rebuild(world, stamp);
        }
    }

    /// 原始行按深度优先排列。搜索和折叠只影响 visible，不能裁掉选中分支的后代。
    pub(super) fn branch(&mut self, state: &super::EditorState, root: EntityId) -> Vec<EntityId> {
        self.refresh(state);
        let Some(start) = self.rows.iter().position(|row| row.0 == root) else {
            return Vec::new();
        };
        let depth = self.rows[start].1;
        std::iter::once(root)
            .chain(
                self.rows[start + 1..]
                    .iter()
                    .take_while(|row| row.1 > depth)
                    .map(|row| row.0),
            )
            .collect()
    }

    fn rebuild(&mut self, world: &World, stamp: (u64, Option<u64>)) {
        let mut children = HashMap::<EntityId, Vec<EntityId>>::new();
        let mut ids: Vec<_> = world.entity_keys().collect();
        ids.sort_unstable_by_key(|&(id, _)| id);
        let mut roots = Vec::new();
        for &(id, key) in &ids {
            match world
                .get::<Parent>(key)
                .map(|p| p.entity)
                .filter(|&p| world.key(p).is_some())
            {
                Some(p) => children.entry(p).or_default().push(id),
                None => roots.push(id),
            }
        }
        self.rows.clear();
        let mut stack = Vec::new();
        let mut seen = HashSet::new();
        // 迭代遍历避免深树爆栈，失去父级或含环的对象仍然可见。
        for id in roots.into_iter().chain(ids.into_iter().map(|p| p.0)) {
            if seen.contains(&id) {
                continue;
            }
            stack.push((id, 0));
            while let Some((id, depth)) = stack.pop() {
                if !seen.insert(id) {
                    continue;
                }
                self.rows.push((id, depth, children.contains_key(&id)));
                if let Some(branch) = children.get(&id) {
                    stack.extend(branch.iter().rev().map(|&id| (id, depth + 1)));
                }
            }
        }
        self.stamp = Some(stamp);
    }

    fn filter(&mut self, world: &World, query: &str, reveal: Option<EntityId>) {
        if let Some(mut id) = reveal {
            for _ in 0..self.rows.len() {
                let Some(parent) = world.key(id).and_then(|k| world.get::<Parent>(k)) else {
                    break;
                };
                id = parent.entity;
                self.collapsed.remove(&id);
            }
        }
        self.visible.clear();
        let mut hidden_below = usize::MAX;
        for (i, &(id, depth, branch)) in self.rows.iter().enumerate() {
            if query.is_empty() {
                if depth > hidden_below {
                    continue;
                }
                hidden_below = if branch && self.collapsed.contains(&id) {
                    depth
                } else {
                    usize::MAX
                };
            } else if !world
                .key(id)
                .and_then(|key| world.get::<Name>(key))
                .is_some_and(|n| n.value.to_lowercase().contains(query))
                && !id.to_string().contains(query.trim_start_matches('#'))
            {
                continue;
            }
            self.visible.push(i);
        }
    }
}

impl EditorApp<'_> {
    pub(super) fn hierarchy(&mut self, ui: &mut egui::Ui) {
        let world = self.state.world();
        self.tree.refresh(&self.state);
        heading(ui, Icon::Layers, "Hierarchy", self.tree.rows.len());
        let edit = search(ui, &mut self.object_query, "Search objects");
        let selected = self.state.selected();
        let reveal = selected.filter(|_| selected != self.last_selection || edit.changed());
        self.last_selection = selected;
        let query = self.object_query.trim().to_lowercase();
        self.tree.filter(world, &query, reveal);
        if self.tree.visible.is_empty() {
            ui.colored_label(
                MUTED,
                if query.is_empty() {
                    "Empty scene"
                } else {
                    "No matching objects"
                },
            );
            return;
        }
        let stride = 24.;
        ui.spacing_mut().item_spacing.y = 0.;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("objects")
            .auto_shrink([false, true]);
        if edit.changed() {
            area = area.vertical_scroll_offset(0.);
        }
        if let Some(id) = reveal {
            if let Some(i) = self
                .tree
                .visible
                .iter()
                .position(|&idx| self.tree.rows[idx].0 == id)
            {
                area = area.vertical_scroll_offset(
                    (i as f32 * stride - ui.available_height() * 0.5).max(0.),
                );
            }
        }
        let mut focus = false;
        area.show_rows(ui, stride, self.tree.visible.len(), |ui, rows| {
            for &i in &self.tree.visible[rows] {
                let (id, depth, has_children) = self.tree.rows[i];
                let world = self.state.world();
                let Some(key) = world.key(id) else { continue };
                let row = self.state.entity_row(id, key);
                let (symbol, color) = if world.get::<Camera>(key).is_some() {
                    (Icon::Camera, GOLD)
                } else if world.get::<PrefabInstance>(key).is_some() {
                    (Icon::Layers, BLUE)
                } else if world.get::<UiElement>(key).is_some() {
                    (Icon::Image, egui::Color32::from_rgb(178, 142, 247))
                } else if world.get::<MeshRenderer>(key).is_some() {
                    (Icon::Cube, egui::Color32::from_rgb(137, 194, 239))
                } else {
                    (Icon::Details, MUTED)
                };
                let (_, rect) = ui.allocate_space(vec2(ui.available_width(), stride));
                let indent = depth.min(6) as f32 * 12.;
                let arrow =
                    egui::Rect::from_min_size(rect.min + vec2(indent, 0.), vec2(16., stride));
                let fold = has_children && query.is_empty();
                let mut area = rect;
                if fold {
                    area.min.x = arrow.right();
                }
                let res = ui.interact(
                    area,
                    ui.make_persistent_id(("row", id)),
                    egui::Sense::click(),
                );
                let p = &ui.painter().clone();
                if selected == Some(id) || res.hovered() || i % 2 == 1 {
                    p.rect_filled(
                        rect,
                        2.,
                        if selected == Some(id) {
                            ACTIVE
                        } else if res.hovered() {
                            BORDER
                        } else {
                            egui::Color32::from_rgb(39, 42, 47)
                        },
                    );
                }
                if fold {
                    let collapsed = self.tree.collapsed.contains(&id);
                    let mut arrow_res = ui.interact(
                        arrow,
                        ui.make_persistent_id(("fold", id)),
                        egui::Sense::click(),
                    );
                    arrow_res.rect =
                        egui::Rect::from_center_size(arrow.center(), egui::Vec2::splat(11.));
                    egui::collapsing_header::paint_default_icon(
                        ui,
                        if collapsed { 0. } else { 1. },
                        &arrow_res,
                    );
                    if arrow_res.clicked() {
                        if collapsed {
                            self.tree.collapsed.remove(&id);
                        } else {
                            self.tree.collapsed.insert(id);
                        }
                    }
                }
                let center = pos2(arrow.right() + 9., rect.center().y);
                glyph(
                    p,
                    egui::Rect::from_center_size(center, vec2(15., 15.)),
                    symbol,
                    color,
                );
                let label = format!("{id}  {}", row.name);
                let mut job = egui::text::LayoutJob::simple_singleline(
                    label.clone(),
                    egui::FontId::proportional(13.),
                    INK,
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(
                    (rect.right() - center.x - 26.).max(5.),
                );
                let text = p.layout_job(job);
                p.galley(
                    pos2(center.x + 15., center.y - text.size().y / 2.),
                    text,
                    INK,
                );
                if res.clicked() {
                    self.state.select(Some(id));
                    // 树内点击后保持行的位置，双击的第二次按下仍命中同一个对象。
                    self.last_selection = self.state.selected();
                }
                if res.double_clicked() && !self.state.is_playing() {
                    focus = true;
                }
                res.on_hover_text(match row.parent {
                    Some(parent) => format!("{label}  (parent {parent})"),
                    None => label,
                });
            }
        });
        if focus {
            self.focus_selection();
        }
    }
}
