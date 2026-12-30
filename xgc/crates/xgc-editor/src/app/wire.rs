//! 相机和碰撞体线框共用裁剪和描边，线条只画在场景视口内。
use super::{
    theme::{GOLD, GREEN},
    EditorApp,
};
use eframe::egui::{self, pos2, Rect};
use xgc_render::{transform_point, Mat4};
use xgc_sim::ColliderSnapshot;
mod contacts;

impl EditorApp<'_> {
    pub(super) fn collider_selection(&self) -> impl Iterator<Item = super::EntityId> + '_ {
        self.state
            .selected()
            .into_iter()
            .chain(self.state.group().iter().copied())
            .filter(|id| !self.tree.hidden().contains(id))
    }

    pub(super) fn draw_collider(&self, painter: &egui::Painter, rect: Rect, view: Mat4) {
        if !self.show_collision {
            return;
        }
        let paint = |shape: &ColliderSnapshot| {
            let color = if shape.sensor { GOLD } else { GREEN };
            for edge in shape.edges() {
                let [a, b] = edge.map(|[x, y, z]| transform_point(view, [x, y, z, 1.]));
                stroke(painter, rect, a, b, color);
            }
        };
        if self.state.is_playing() {
            let Some(id) = self.collider_selection().next() else {
                return;
            };
            if let Ok(sample) = self.paused_sample(id) {
                paint(&sample.collider);
                for (other, shape) in sample.peers {
                    if !self.tree.hidden().contains(&other) {
                        paint(&shape);
                    }
                }
            }
            return;
        }
        let world = self
            .gizmo
            .as_ref()
            .map_or_else(|| self.state.world(), |drag| &drag.world);
        for id in self.collider_selection() {
            if let Some(shape) = world
                .key(id)
                .and_then(|key| ColliderSnapshot::read(world, key).ok())
            {
                paint(&shape);
            }
        }
    }
}

pub(super) fn stroke(
    p: &egui::Painter,
    rect: Rect,
    a: [f32; 4],
    b: [f32; 4],
    color: egui::Color32,
) {
    if let Some(pair) = line(a, b, rect) {
        p.line_segment(
            pair,
            egui::Stroke::new(2.5, egui::Color32::from_black_alpha(120)),
        );
        p.line_segment(pair, egui::Stroke::new(1.25, color));
    }
}

pub(super) fn line(a: [f32; 4], b: [f32; 4], rect: Rect) -> Option<[egui::Pos2; 2]> {
    let planes = |[x, y, z, w]: [f32; 4]| [w + x, w - x, w + y, w - y, z, w - z];
    let (mut lo, mut hi) = (0_f32, 1_f32);
    for (start, end) in planes(a).into_iter().zip(planes(b)) {
        if !start.is_finite() || !end.is_finite() || (start < 0. && end < 0.) {
            return None;
        }
        if start < 0. {
            lo = lo.max(start / (start - end));
        }
        if end < 0. {
            hi = hi.min(start / (start - end));
        }
    }
    if lo > hi {
        return None;
    }
    let project = |t: f32| {
        let c = |i: usize| a[i] * (1. - t) + b[i] * t;
        let w = c(3);
        if w <= 0. {
            return None;
        }
        Some(pos2(
            rect.center().x + c(0) / w * rect.width() * 0.5,
            rect.center().y - c(1) / w * rect.height() * 0.5,
        ))
    };
    Some([project(lo)?, project(hi)?])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clips_cross_screen_edges_and_behind_the_eye_before_dividing() {
        let rect = Rect::from_min_max(pos2(20., 30.), pos2(220., 130.));
        assert_eq!(
            line([-2., 0., 0.5, 1.], [2., 0., 0.5, 1.], rect),
            Some([pos2(20., 80.), pos2(220., 80.)])
        );
        assert!(line([0., 0., -2., -1.], [0., 0., -1., -0.1], rect).is_none());
        let edge = line([0., 0., -2., -1.], [0.2, 0., 0.5, 1.], rect).unwrap();
        assert!(edge.into_iter().all(|p| rect.contains(p)));
    }
}
