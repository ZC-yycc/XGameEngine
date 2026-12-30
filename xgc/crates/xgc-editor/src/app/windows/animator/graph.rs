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
        let cursor = r.hover_pos();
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
        for (i, e) in m.transitions.iter().enumerate() {
            let Some(a) = e.from.as_deref().map_or(Some(m.states.len()), index) else {
                continue;
            };
            let Some(b) = index(&e.to) else { continue };
            let lane = counts.entry((a, b)).or_insert(0usize);
            let from = nodes[a];
            let to = nodes[b];
            let dir = (to.center() - from.center()).normalized();
            let gap = if dir.y.abs() > dir.x.abs() { 18. } else { 12. };
            let offset = vec2(-dir.y, dir.x) * (gap + *lane as f32 * 7.) * scale;
            *lane += 1;
            let points = if a == b {
                let p = from.right_center();
                vec![
                    p - vec2(0., 9.) * scale,
                    p + vec2(26., -9.) * scale,
                    p + vec2(26., 9.) * scale,
                    p + vec2(0., 9.) * scale,
                ]
            } else {
                let length =
                    (from.width() * 0.5 / dir.x.abs()).min(from.height() * 0.5 / dir.y.abs());
                if !length.is_finite() {
                    continue;
                }
                let start = from.center() + dir * length + offset;
                let end = to.center() - dir * length + offset;
                if (a / cols == b / cols && a.abs_diff(b) > 1)
                    || (a % cols == b % cols && (a / cols).abs_diff(b / cols) > 1)
                {
                    // 纵向排列时要绕过节点的半宽，横向只需让开半高。
                    let clearance = if dir.y.abs() > dir.x.abs() {
                        from.width()
                    } else {
                        from.height()
                    };
                    let bend = offset.normalized() * (clearance * 0.5 + 3. * scale);
                    vec![
                        start,
                        start + dir * 12. * scale + bend,
                        end - dir * 12. * scale + bend,
                        end,
                    ]
                } else {
                    vec![start, end]
                }
            };
            let mid = points.len() / 2;
            let label = points[mid - 1].lerp(points[mid], 0.5);
            let tag = Rect::from_center_size(label, vec2(26., 19.) * scale.min(1.25));
            let hovered = cursor.is_some_and(|p| {
                tag.contains(p)
                    || points
                        .windows(2)
                        .any(|line| distance(line[0], line[1], p) < 5.)
            });
            if hovered {
                hit = Some(Pick::Edge(i));
                hint = Some(format!("{}   {}", ends(e), condition(e)));
            }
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
            if scale > 0.55 {
                painter.rect_filled(tag, 3., if selected { ACTIVE } else { BAR });
                painter.text(
                    label,
                    Align2::CENTER_CENTER,
                    format!("#{}", i + 1),
                    FontId::proportional(12. * scale.min(1.2)),
                    INK,
                );
            }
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
        if r.clicked() {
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
