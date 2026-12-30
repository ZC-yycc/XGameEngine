//! 以当前机位、LOD 和动画姿态求有向边。背面也参与相邻关系，开边始终保留。
use super::super::{egui, theme::*, wire, EditorApp};
use std::collections::BTreeMap;
use xgc_render::{transform_point, Mat4};

const MAX_TRIANGLES: usize = 32_768;
type Vertex = [u32; 3];

#[derive(Default)]
struct Edges {
    sides: BTreeMap<[Vertex; 2], (u8, u32)>,
    triangles: usize,
}

fn encode(p: [f32; 3]) -> Vertex {
    p.map(|v| if v == 0. { 0 } else { v.to_bits() })
}
fn clip(view: Mat4, [x, y, z]: [f32; 3]) -> [f32; 4] {
    transform_point(view, [x, y, z, 1.])
}

impl Edges {
    fn add(&mut self, view: Mat4, triangle: [[f32; 3]; 3]) {
        self.triangles += 1;
        if self.triangles > MAX_TRIANGLES {
            return;
        }
        let [a, b, c] = triangle.map(|p| clip(view, p));
        // 透视除法之前取二维齐次有向面积，穿过眼平面的三角形也无需除以零。
        let signed = a[0] * (b[1] * c[3] - b[3] * c[1])
            + a[1] * (b[3] * c[0] - b[0] * c[3])
            + a[3] * (b[0] * c[1] - b[1] * c[0]);
        let flag = if signed > 0. {
            1
        } else if signed < 0. {
            2
        } else {
            4
        };
        let vertices = triangle.map(encode);
        for i in 0..3 {
            let a = vertices[i];
            let b = vertices[(i + 1) % 3];
            if a == b {
                continue;
            }
            let side = self.sides.entry([a.min(b), a.max(b)]).or_default();
            side.0 |= flag;
            side.1 += 1;
        }
    }

    fn segments(
        &self,
        view: Mat4,
        rect: egui::Rect,
    ) -> impl Iterator<Item = ([egui::Pos2; 2], bool)> + '_ {
        self.sides
            .iter()
            .filter_map(move |(vertices, &(sides, count))| {
                let [a, b] = vertices.map(|v| clip(view, v.map(f32::from_bits)));
                let outline = count == 1 || sides.count_ones() > 1;
                Some((wire::line(a, b, rect)?, outline))
            })
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn selection_edges(
        &mut self,
        p: &egui::Painter,
        rect: egui::Rect,
        camera: (Mat4, [f32; 3]),
    ) {
        if !(self.gizmos.outline || self.gizmos.wire) {
            return;
        }
        let mut ids = if let Some(id) = self.state.selected() {
            self.tree.branch(&self.state, id)
        } else {
            self.state.group().to_vec()
        };
        ids.retain(|id| !self.tree.hidden().contains(id));
        if ids.is_empty() {
            return;
        }
        let Some(viewport) = self.viewport.as_mut() else {
            return;
        };
        let world = self
            .gizmo
            .as_ref()
            .map_or_else(|| self.state.world(), |d| &d.world);
        let mut edges = Edges::default();
        let (matrix, eye) = camera;
        let result = viewport
            .renderer
            .visit_selection_triangles(world, &ids, Some(eye), |face| edges.add(matrix, face));
        let problem = if result.is_err() {
            Some("Selection geometry unavailable".to_owned())
        } else if edges.triangles > MAX_TRIANGLES {
            Some(format!(
                "{} triangles exceed the {} edge preview limit",
                edges.triangles, MAX_TRIANGLES
            ))
        } else {
            None
        };
        if let Some(msg) = problem {
            let pos = rect.left_top() + egui::vec2(10., 8.);
            p.rect_filled(
                egui::Rect::from_min_size(pos, egui::vec2(342., 24.)),
                3.,
                BASE,
            );
            p.text(
                pos + egui::vec2(6., 12.),
                egui::Align2::LEFT_CENTER,
                msg,
                egui::FontId::proportional(13.),
                GOLD,
            );
            return;
        }
        for (points, silhouette) in edges.segments(matrix, rect) {
            if silhouette && self.gizmos.outline {
                p.line_segment(points, egui::Stroke::new(3.25, BASE));
                p.line_segment(points, egui::Stroke::new(1.75, GOLD));
            } else if self.gizmos.wire {
                p.line_segment(
                    points,
                    egui::Stroke::new(1., egui::Color32::from_rgba_unmultiplied(68, 196, 255, 196)),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gizmos_square_diagonal_only_appears_as_wire() {
        let [a, b, c, d] = [
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
        ];
        let view = xgc_render::IDENTITY;
        let mut edges = Edges::default();
        edges.add(view, [a, b, c]);
        edges.add(view, [a, c, d]);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(100.));
        assert_eq!(edges.segments(view, rect).count(), 5);
        assert_eq!(
            edges
                .segments(view, rect)
                .filter(|(_, outline)| *outline)
                .count(),
            4
        );
    }
}
