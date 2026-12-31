//! 变换手柄的投影、命中和位移。绘制和拾取消费同一组线段，坐标单位为视口逻辑像素。
use crate::transform_ops::drag::{Gizmo, GizmoMode, TransformDrag};
use crate::EditorState;
use xgc_render::{transform_point, Mat4};
use xgc_world::World;

type Point = [f32; 2];

/// 返回相对视口左上角的位置。只裁剪深度，横跨视口边缘的线由绘制方裁剪。
pub(crate) fn project(mvp: Mat4, [x, y, z]: [f32; 3], size: Point) -> Option<Point> {
    let [x, y, z, w] = transform_point(mvp, [x, y, z, 1.]);
    if !size.iter().all(|d| d.is_finite() && *d > 0.)
        || !w.is_finite()
        || w <= 1e-6
        || !(0.0..=w).contains(&z)
    {
        return None;
    }
    let pixel = [
        (x / w * 0.5 + 0.5) * size[0],
        (1. - (y / w * 0.5 + 0.5)) * size[1],
    ];
    pixel.iter().all(|v| v.is_finite()).then_some(pixel)
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: Point, b: Point) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

fn length([x, y]: Point) -> f32 {
    x.hypot(y)
}

fn distance_to_segment(point: Point, start: Point, end: Point) -> f32 {
    let segment = sub(end, start);
    let offset = sub(point, start);
    let length_sq = dot(segment, segment);
    if length_sq <= f32::EPSILON {
        return length(offset);
    }
    let t = (dot(offset, segment) / length_sq).clamp(0., 1.);
    length(sub(offset, segment.map(|d| d * t)))
}

#[derive(Clone, Copy)]
enum Motion {
    Linear(Point),
    Ring { origin: Point, u: Point, v: Point },
}

#[derive(Clone, Copy)]
pub(crate) struct Handle {
    pub axis: Option<usize>,
    motion: Motion,
}

impl Handle {
    pub(crate) fn delta(self, from: Point, to: Point) -> f32 {
        match self.motion {
            Motion::Linear(direction) => dot(sub(to, from), direction),
            Motion::Ring { origin, u, v } => {
                let (a, b) = (sub(from, origin), sub(to, origin));
                if length(a).min(length(b)) < 5. {
                    return 0.;
                }
                let angle = |d| cross(u, d).atan2(cross(d, v));
                let step = angle(b) - angle(a);
                step.sin().atan2(step.cos()).to_degrees()
            }
        }
    }
}

pub(crate) struct Drag {
    pub preview: TransformDrag,
    pub handle: Handle,
    pub last: Point,
}

/// 主视口、辅助线、图标、描边和相机预览都不能继续展示过期的拖动结果。
pub(crate) fn scene_world<'a>(state: &'a EditorState, drag: Option<&'a Drag>) -> &'a World {
    drag.filter(|drag| drag.preview.current(state))
        .map_or_else(|| state.world(), |drag| drag.preview.world())
}

impl Drag {
    /// 最后的指针位置可能来自松键后的悬停。松键采样一旦存在，它就是手势终点。
    pub(crate) fn update(
        &mut self,
        cursor: Option<Point>,
        released_at: Option<Point>,
        step: Option<f32>,
    ) -> Result<(), String> {
        if let Some(pos) = released_at.or(cursor) {
            self.preview
                .update(self.handle.delta(self.last, pos), step)?;
            self.last = pos;
        }
        Ok(())
    }
}

pub(crate) enum Guide<'a> {
    Axis {
        axis: usize,
        start: Point,
        end: Point,
    },
    Ring {
        axis: usize,
        points: &'a [Point],
    },
    Center {
        origin: Point,
        hovered: bool,
    },
}

impl Gizmo {
    pub(crate) fn guides(
        &self,
        view: Mat4,
        min: Point,
        size: Point,
        pointer: Option<Point>,
        mut draw: impl FnMut(Guide<'_>),
    ) -> Option<Handle> {
        let pixel = |p| {
            let relative = project(view, p, size)?;
            let point = [min[0] + relative[0], min[1] + relative[1]];
            point.iter().all(|v| v.is_finite()).then_some(point)
        };
        let origin = pixel(self.center)?;
        if !self.length.is_finite() || self.length <= 0. {
            return None;
        }
        let vectors = self.axes.map(|axis| {
            let tip = std::array::from_fn(|j| self.center[j] + axis[j] * self.length);
            pixel(tip).map(|end| sub(end, origin))
        });

        let mut nearest = None;
        let mut limit = if self.mode == GizmoMode::Rotate {
            8.
        } else {
            11.
        };
        let mut offer = |axis, a, b, motion| {
            if let Some(p) = pointer {
                let distance = distance_to_segment(p, a, b);
                if distance < limit {
                    nearest = Some(Handle {
                        axis: Some(axis),
                        motion,
                    });
                    limit = distance;
                }
            }
        };
        for (axis, &vector) in vectors.iter().enumerate() {
            if self.mode == GizmoMode::Rotate {
                let (Some(u), Some(v)) = (vectors[(axis + 1) % 3], vectors[(axis + 2) % 3]) else {
                    continue;
                };
                let extent = dot(u, u).max(dot(v, v));
                if extent < 4. {
                    continue;
                }
                // 侧看时椭圆退化成线，沿切线拖动，避免反解不稳定的角度。
                let ring = cross(u, v).abs() > 0.22 * extent;
                let points: [Point; 81] = std::array::from_fn(|i| {
                    let (sin, cos) = (i as f32 * std::f32::consts::TAU / 80.).sin_cos();
                    std::array::from_fn(|j| origin[j] + u[j] * cos + v[j] * sin)
                });
                for pair in points.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let motion = if ring {
                        Motion::Ring { origin, u, v }
                    } else {
                        let tangent = sub(b, a);
                        let pixels = length(tangent);
                        if pixels <= f32::EPSILON {
                            continue;
                        }
                        Motion::Linear(tangent.map(|v| v / pixels))
                    };
                    offer(axis, a, b, motion);
                }
                draw(Guide::Ring {
                    axis,
                    points: &points,
                });
            } else if let Some(vector) = vector {
                let pixels = length(vector);
                if pixels < 2. {
                    continue;
                }
                let end = [origin[0] + vector[0], origin[1] + vector[1]];
                let factor = if self.mode == GizmoMode::Scale {
                    1. / 80.
                } else {
                    self.length / pixels
                };
                offer(
                    axis,
                    origin,
                    end,
                    Motion::Linear(vector.map(|v| v / pixels * factor)),
                );
                draw(Guide::Axis {
                    axis,
                    start: origin,
                    end,
                });
            }
        }
        if self.mode == GizmoMode::Scale {
            let hovered = pointer.is_some_and(|p| length(sub(p, origin)) <= 10.);
            draw(Guide::Center { origin, hovered });
            if hovered {
                return Some(Handle {
                    axis: None,
                    motion: Motion::Linear([1. / 80., -1. / 80.]),
                });
            }
        }
        nearest
    }
}

#[cfg(test)]
mod tests;
