//! 画出来的每段轴线或圆弧同时用作拾取几何。小角度观察圆环时只取切线，避免反解接近退化的椭圆。
use super::{egui, project, theme::*, GizmoMode, Triple};
use crate::gizmo::distance_to_segment;
use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};
use xgc_render::Mat4;

#[derive(Clone, Copy)]
enum Motion {
    Linear(Vec2),
    Ring { origin: Pos2, u: Vec2, v: Vec2 },
}

#[derive(Clone, Copy)]
pub(super) struct Handle {
    pub axis: Option<usize>,
    motion: Motion,
}

impl Handle {
    pub fn delta(self, from: Pos2, to: Pos2) -> f32 {
        match self.motion {
            Motion::Linear(direction) => (to - from).dot(direction),
            Motion::Ring { origin, u, v } => {
                if from.distance(origin).min(to.distance(origin)) < 5. {
                    return 0.;
                }
                let angle = |p: Pos2| {
                    let d = p - origin;
                    u.rot90().dot(d).atan2(d.rot90().dot(v))
                };
                let a = angle(to) - angle(from);
                a.sin().atan2(a.cos()).to_degrees()
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Shape {
    pub center: Triple,
    pub axes: [Triple; 3],
    pub length: f32,
    pub mode: GizmoMode,
}

impl Shape {
    pub fn paint(
        &self,
        painter: &Painter,
        rect: Rect,
        view: Mat4,
        pointer: Option<Pos2>,
        active: Option<Handle>,
    ) -> Option<Handle> {
        let pixel = |p| project(view, p, rect.size().into()).map(|p| p + rect.min.to_vec2());
        let origin = pixel(self.center)?;
        let vectors: [Vec2; 3] = std::array::from_fn(|i| {
            let point = std::array::from_fn(|j| self.center[j] + self.axes[i][j] * self.length);
            pixel(point).unwrap_or(origin) - origin
        });
        let mut nearest = None;
        let mut limit = if self.mode == GizmoMode::Rotate {
            8.
        } else {
            11.
        };
        let shadow = Stroke::new(4., Color32::from_black_alpha(150));
        let mut offer = |a, b, handle| {
            if let Some(p) = pointer {
                let distance = distance_to_segment(p, a, b);
                if distance < limit {
                    nearest = Some(handle);
                    limit = distance;
                }
            }
        };
        for (i, &vec) in vectors.iter().enumerate() {
            let color = if active.is_some_and(|h| h.axis == Some(i)) {
                GOLD
            } else {
                AXES[i]
            };
            let stroke = Stroke::new(2.5, color);
            if self.mode == GizmoMode::Rotate {
                let u = vectors[(i + 1) % 3];
                let v = vectors[(i + 2) % 3];
                let ring = u.rot90().dot(v).abs() > 0.22 * u.length_sq().max(v.length_sq());
                let mut prev = origin + u;
                let mut points = vec![prev];
                for segment in 1..=80 {
                    let (sin, cos) = (segment as f32 * std::f32::consts::TAU / 80.).sin_cos();
                    let next = origin + u * cos + v * sin;
                    let motion = if ring {
                        Motion::Ring { origin, u, v }
                    } else {
                        Motion::Linear((next - prev).normalized())
                    };
                    offer(
                        prev,
                        next,
                        Handle {
                            axis: Some(i),
                            motion,
                        },
                    );
                    points.push(next);
                    prev = next;
                }
                painter.add(egui::Shape::line(points.clone(), shadow));
                painter.add(egui::Shape::line(points, stroke));
                continue;
            }
            let pixels = vec.length();
            if pixels < 2. {
                continue;
            }
            let d = vec / pixels;
            let end = origin + vec;
            painter.line_segment([origin, end], shadow);
            painter.line_segment([origin, end], stroke);
            let factor = if self.mode == GizmoMode::Scale {
                1. / 80.
            } else {
                self.length / pixels
            };
            offer(
                origin,
                end,
                Handle {
                    axis: Some(i),
                    motion: Motion::Linear(d * factor),
                },
            );
            if self.mode == GizmoMode::Translate {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        end + d * 4.,
                        end - d * 8. + d.rot90() * 4.,
                        end - d * 8. - d.rot90() * 4.,
                    ],
                    color,
                    Stroke::NONE,
                ));
            } else {
                painter.rect_filled(Rect::from_center_size(end, Vec2::splat(10.)), 1., color);
            }
        }
        if self.mode == GizmoMode::Scale {
            let inside = pointer.is_some_and(|p| p.distance(origin) <= 10.);
            let fill = if inside || active.is_some_and(|h| h.axis.is_none()) {
                GOLD
            } else {
                INK
            };
            painter.add(egui::Shape::convex_polygon(
                [Vec2::UP, Vec2::RIGHT, Vec2::DOWN, Vec2::LEFT]
                    .map(|v| origin + v * 9.)
                    .to_vec(),
                fill,
                Stroke::new(1.5, BASE),
            ));
            if inside {
                return Some(Handle {
                    axis: None,
                    motion: Motion::Linear(egui::vec2(1., -1.) / 80.),
                });
            }
        }
        nearest
    }
}
