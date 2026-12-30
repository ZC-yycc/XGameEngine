//! 只保存工作区里的画布操作，状态、边与条件取自同一张运行图。
use super::{condition, ends, Layer, Pick, StateMachine};
use crate::app::theme::*;
use eframe::egui::{self, vec2, Align2, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::collections::BTreeMap;

pub(super) struct Canvas {
    pan: Vec2,
    zoom: f32,
    positions: BTreeMap<String, Vec2>,
    drag: Option<usize>,
    pub(super) pick: Option<Pick>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: 1.,
            positions: Default::default(),
            drag: None,
            pick: None,
        }
    }
}

impl Canvas {
    pub(super) fn controls(&mut self, ui: &mut Ui) {
        if ui.small_button("Zoom Out").clicked() {
            self.zoom = (self.zoom / 1.2).max(0.4);
        }
        if ui.small_button("Zoom In").clicked() {
            self.zoom = (self.zoom * 1.2).min(3.);
        }
        if ui
            .small_button("Frame All")
            .on_hover_text("Restore automatic layout and center the graph")
            .clicked()
        {
            self.pan = Vec2::ZERO;
            self.zoom = 1.;
            self.positions.clear();
        }
    }
    pub(super) fn draw(&mut self, ui: &mut Ui, m: &StateMachine, layer: &Layer<'_>, playing: bool) {
        let size = ui.available_size().max(vec2(24., 80.));
        let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2., BASE);
        let vertical = size.x < 500. && size.y > size.x;
        let any = m.transitions.iter().any(|e| e.from.is_none());
        let count = m.states.len() + usize::from(any);
        let cols = if vertical { 1 } else { count.min(4) };
        let rows = count.div_ceil(cols);
        let step = vec2(255., 130.);
        let extent = vec2(
            (cols - 1) as f32 * step.x + 185.,
            (rows - 1) as f32 * step.y + 100.,
        );
        let fit = (size.x / extent.x).min(size.y / extent.y).clamp(0.15, 1.);
        let center = rect.center();
        if r.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0. {
                let old = self.zoom;
                self.zoom = (old * (scroll * 0.004).exp()).clamp(0.4, 3.);
                let cursor = r.hover_pos().unwrap_or(center) - center;
                self.pan = cursor - (cursor - self.pan) * self.zoom / old;
            }
        }
        let scale = fit * self.zoom;
        let origin = center + self.pan;
        let interval = (24. * scale).max(12.);
        for x in 0..=(size.x / interval).ceil() as usize {
            painter.vline(
                rect.left() + (origin.x - rect.left()).rem_euclid(interval) + x as f32 * interval,
                rect.y_range(),
                Stroke::new(1., PANEL),
            );
        }
        for y in 0..=(size.y / interval).ceil() as usize {
            painter.hline(
                rect.x_range(),
                rect.top() + (origin.y - rect.top()).rem_euclid(interval) + y as f32 * interval,
                Stroke::new(1., PANEL),
            );
        }
        let nodes: Vec<_> = (0..count)
            .map(|i| {
                let loc = vec2(
                    (i % cols) as f32 - (cols - 1) as f32 * 0.5,
                    (i / cols) as f32 - (rows - 1) as f32 * 0.5,
                );
                let offset = m
                    .states
                    .get(i)
                    .and_then(|s| self.positions.get(&s.name))
                    .copied()
                    .unwrap_or_default();
                Rect::from_center_size(
                    origin + (loc * step + offset) * scale,
                    vec2(148., 56.) * scale,
                )
            })
            .collect();
        let node_at = |p: Pos2| nodes.iter().rposition(|rect| rect.contains(p));
        // 松手后同一帧可能又移到另一条边或离开窗口。只有已被画布接收的单击才按释放位置拾取。
        let clicked = r.clicked_by(egui::PointerButton::Primary);
        let cursor = if clicked {
            ui.input(|input| {
                input.events.iter().rev().find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        ..
                    } => Some(*pos),
                    _ => None,
                })
            })
        } else {
            r.hover_pos()
        };
        if r.drag_started() {
            self.drag = ui.input(|i| i.pointer.press_origin()).and_then(node_at);
        }
        if r.dragged() {
            if let Some(s) = self.drag.and_then(|i| m.states.get(i)) {
                *self.positions.entry(s.name.clone()).or_default() += r.drag_delta() / scale;
            } else {
                self.pan += r.drag_delta();
            }
            ui.ctx().request_repaint();
        }
        if r.drag_stopped() {
            self.drag = None;
        }
        let mut hit = None;
        let mut hint = None;
        let index = |name: &str| m.states.iter().position(|s| s.name == name);
        let previous = layer.previous();
        let mut counts = BTreeMap::new();
        // 可能有多条边共享起终点。播放副本只有来源剪辑，不能谎报实际选择的是哪条边。
        let active_edge = previous.and_then(|name| {
            let mut candidates = m.transitions.iter().enumerate().filter(|(_, edge)| {
                edge.to == layer.current && edge.from.as_deref().is_none_or(|s| s == name)
            });
            let (i, _) = candidates.next()?;
            candidates.next().is_none().then_some(i)
        });
        let mut edges = Vec::new();
        for (i, e) in m.transitions.iter().enumerate() {
            let Some(a) = e.from.as_deref().map_or(Some(m.states.len()), index) else {
                continue;
            };
            let Some(b) = index(&e.to) else {
                continue;
            };
            let lane = counts.entry((a, b)).or_insert(0usize);
            let points = route(&nodes, cols, a, b, *lane, scale);
            *lane += 1;
            if points.is_empty() {
                continue;
            }
            let mid = points.len() / 2;
            let label = points[mid - 1].lerp(points[mid], 0.5);
            edges.push(EdgePath {
                index: i,
                points,
                tag: Rect::from_center_size(label, TAG * scale.min(1.25)),
            });
        }
        // 命中优先级与绘制顺序统一。编号优先于连线，交叉处选择最近的线。
        let labels = scale > 0.55;
        if let Some(p) = cursor {
            if let Some((i, _)) = edges
                .iter()
                .filter_map(|e| Some((e.index, e.hit(p, labels)?)))
                .min_by(|(_, a), (_, b)| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
            {
                let edge = &m.transitions[i];
                hit = Some(Pick::Edge(i));
                hint = Some(format!("{}   {}", ends(edge), condition(edge)));
            }
        }
        let mut tags = Vec::new();
        for EdgePath {
            index: i,
            points,
            tag,
        } in edges
        {
            let hovered = hit == Some(Pick::Edge(i));
            let selected = self.pick == Some(Pick::Edge(i));
            let active = playing && active_edge == Some(i);
            let color = if selected || hovered {
                BLUE
            } else if active {
                GREEN
            } else {
                MUTED
            };
            let end = points[points.len() - 1];
            let v = (end - points[points.len() - 2]).normalized() * 9. * scale;
            painter.add(egui::Shape::line(
                points,
                Stroke::new(if active || selected { 2.5 } else { 1.5 }, color),
            ));
            let wing = vec2(-v.y, v.x) * 0.58;
            painter.add(egui::Shape::convex_polygon(
                vec![end, end - v + wing, end - v - wing],
                color,
                Stroke::NONE,
            ));
            if labels {
                tags.push((i, tag, selected));
            }
        }
        for (i, tag, selected) in tags {
            painter.rect_filled(tag, 3., if selected { ACTIVE } else { BAR });
            painter.text(
                tag.center(),
                Align2::CENTER_CENTER,
                format!("#{}", i + 1),
                FontId::proportional(12. * scale.min(1.2)),
                INK,
            );
        }

        for (i, &node) in nodes.iter().enumerate() {
            let state = m.states.get(i);
            let name = state.map_or("Any State", |s| s.name.as_str());
            let hovered = cursor.is_some_and(|p| node.contains(p));
            let selected = self.pick == Some(Pick::State(i));
            let active = playing && state.is_some() && layer.current == name;
            let entry = state.is_some() && m.initial == name;
            let old = previous == Some(name);
            let outline = if selected || hovered {
                BLUE
            } else if active {
                GREEN
            } else if old || entry {
                GOLD
            } else {
                BORDER
            };
            painter.rect_filled(node, 5., outline);
            painter.rect_filled(node.shrink(2.), 3., if selected { ACTIVE } else { BAR });
            if entry {
                painter.text(
                    node.center_top() - vec2(0., 3.),
                    Align2::CENTER_BOTTOM,
                    "Entry",
                    FontId::proportional(11. * scale.min(1.2)),
                    GOLD,
                );
            }
            let clip = state.map_or("All states", |s| s.clip.as_str());
            let text = painter.with_clip_rect(painter.clip_rect().intersect(node.shrink(3.)));
            text.text(
                node.center() - vec2(0., 9.) * scale,
                Align2::CENTER_CENTER,
                name,
                FontId::proportional(15. * scale.min(1.3)),
                INK,
            );
            text.text(
                node.center() + vec2(0., 9.) * scale,
                Align2::CENTER_CENTER,
                clip,
                FontId::proportional(12. * scale.min(1.3)),
                if selected { INK } else { MUTED },
            );
            if active || old {
                let weight = if active {
                    layer.alpha()
                } else {
                    1. - layer.alpha()
                };
                let p = node.left_bottom() - vec2(0., 3.);
                painter.line_segment(
                    [p, p + vec2(node.width() * weight, 0.)],
                    Stroke::new(3., if active { GREEN } else { GOLD }),
                );
            }
            if hovered {
                hit = state.map(|_| Pick::State(i));
                hint = Some(format!("{name}   {clip}"));
            }
        }
        if clicked {
            self.pick = hit;
            ui.ctx().request_repaint();
        }
        if let Some(hint) = hint {
            r.on_hover_text(hint);
        }
    }
}

fn distance(a: Pos2, b: Pos2, p: Pos2) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_sq().max(1e-6)).clamp(0., 1.);
    p.distance(a + d * t)
}

// 同向连线在节点边缘保持连接，到编号附近再分开。偏移按编号矩形在法线上的投影计算，
// 缩放时与文字同步。反向边使用另一侧，自循环沿右侧交替向上、向下排列。
fn route(nodes: &[Rect], cols: usize, a: usize, b: usize, lane: usize, scale: f32) -> Vec<Pos2> {
    let from = nodes[a];
    let to = nodes[b];
    if a == b {
        let p = from.right_center();
        let shift = lane.div_ceil(2) as f32 * 24. * if lane % 2 == 0 { 1. } else { -1. };
        let port = shift.clamp(-16., 16.);
        return vec![
            p + vec2(0., port - 9.) * scale,
            p + vec2(22., shift - 10.) * scale,
            p + vec2(22., shift + 10.) * scale,
            p + vec2(0., port + 9.) * scale,
        ];
    }
    let dir = (to.center() - from.center()).normalized();
    let length = (from.width() * 0.5 / dir.x.abs()).min(from.height() * 0.5 / dir.y.abs());
    if !length.is_finite() {
        return Vec::new();
    }
    let normal = vec2(-dir.y, dir.x);
    let spacing = normal.abs().dot(TAG) + 5.;
    let gap = spacing * 0.5;
    let port = normal * (gap + 5. * lane as f32) * scale;
    let start = from.clamp(from.center() + dir * length + port);
    let end = to.clamp(to.center() - dir * length + port);
    let across = (a / cols == b / cols && a.abs_diff(b) > 1)
        || (a % cols == b % cols && (a / cols).abs_diff(b / cols) > 1);
    if !across && lane == 0 {
        return vec![start, end];
    }
    let detour = if across {
        normal.abs().dot(from.size()) * 0.5 + 3. * scale
    } else {
        0.
    };
    let desired = detour + (gap + lane as f32 * spacing) * scale;
    let bend = normal * (desired - (start.lerp(end, 0.5) - from.center()).dot(normal));
    let inset = dir * (12. * scale).min(start.distance(end) * 0.25);
    vec![start, start + inset + bend, end - inset + bend, end]
}

const TAG: Vec2 = Vec2::new(26., 19.);

struct EdgePath {
    index: usize,
    points: Vec<Pos2>,
    tag: Rect,
}

impl EdgePath {
    fn hit(&self, p: Pos2, labels: bool) -> Option<(bool, f32)> {
        if labels && self.tag.contains(p) {
            return Some((false, self.tag.center().distance_sq(p)));
        }
        let d = self
            .points
            .windows(2)
            .map(|l| distance(l[0], l[1], p))
            .fold(f32::INFINITY, f32::min);
        (d < 5.).then_some((true, d))
    }
}
