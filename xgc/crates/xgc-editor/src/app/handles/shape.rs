//! 仅负责给投影线段着色并绘制端点，手柄命中和拖动方向由同一份几何决定。
use super::{egui, theme::*, Gizmo, GizmoMode};
use crate::gizmo::{Guide, Handle};
use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};
use xgc_render::Mat4;

impl Gizmo {
    pub(super) fn paint(
        &self,
        painter: &Painter,
        rect: Rect,
        view: Mat4,
        pointer: Option<Pos2>,
        active: Option<Handle>,
    ) -> Option<Handle> {
        let shadow = Stroke::new(4., Color32::from_black_alpha(150));
        let color = |axis: usize| {
            if active.is_some_and(|h| h.axis == Some(axis)) {
                GOLD
            } else {
                AXES[axis]
            }
        };
        self.guides(
            view,
            rect.min.into(),
            rect.size().into(),
            pointer.map(Into::into),
            |guide| match guide {
                Guide::Axis { axis, start, end } => {
                    let (start, end) = (Pos2::from(start), Pos2::from(end));
                    let ink = color(axis);
                    painter.line_segment([start, end], shadow);
                    painter.line_segment([start, end], Stroke::new(2.5, ink));
                    if self.mode == GizmoMode::Translate {
                        let d = (end - start).normalized();
                        painter.add(egui::Shape::convex_polygon(
                            vec![
                                end + d * 4.,
                                end - d * 8. + d.rot90() * 4.,
                                end - d * 8. - d.rot90() * 4.,
                            ],
                            ink,
                            Stroke::NONE,
                        ));
                    } else {
                        painter.rect_filled(Rect::from_center_size(end, Vec2::splat(10.)), 1., ink);
                    }
                }
                Guide::Ring { axis, points } => {
                    let points: Vec<_> = points.iter().copied().map(Pos2::from).collect();
                    painter.add(egui::Shape::line(points.clone(), shadow));
                    painter.add(egui::Shape::line(points, Stroke::new(2.5, color(axis))));
                }
                Guide::Center { origin, hovered } => {
                    let fill = if hovered || active.is_some_and(|h| h.axis.is_none()) {
                        GOLD
                    } else {
                        INK
                    };
                    painter.add(egui::Shape::convex_polygon(
                        [Vec2::UP, Vec2::RIGHT, Vec2::DOWN, Vec2::LEFT]
                            .map(|v| Pos2::from(origin) + v * 9.)
                            .to_vec(),
                        fill,
                        Stroke::new(1.5, BASE),
                    ));
                }
            },
        )
    }
}
