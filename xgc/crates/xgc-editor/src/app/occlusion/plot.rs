//! 取样时在 XZ 平面合并同格点，绘制成本有上限。混合格同时标示保留和剔除。
use super::{
    egui, vec2, EntityId, Ui, ViewVisibility, BAR, BLUE, BORDER, FIELD, GOLD, GREEN, INK, MUTED,
};
use egui::{Align2, FontId, Pos2, Rect, Stroke};
use std::collections::BTreeMap;

pub(super) struct Map {
    center: [f64; 2],
    scale: f64,
    dots: Vec<([f32; 2], [usize; 2])>,
}

fn point(p: [f32; 3]) -> [f64; 2] {
    [p[0] as f64, p[2] as f64]
}

impl Map {
    pub fn new(view: &ViewVisibility) -> Self {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for p in view
            .instances
            .iter()
            .map(|i| point(i.position))
            .chain([point(view.eye)])
        {
            if p.iter().all(|v| v.is_finite()) {
                for axis in 0..2 {
                    min[axis] = min[axis].min(p[axis]);
                    max[axis] = max[axis].max(p[axis]);
                }
            }
        }
        let center = std::array::from_fn(|i| (min[i] + max[i]) * 0.5);
        let scale = (max[0] - min[0]).max(max[1] - min[1]).max(1.);
        let mut map = Self {
            center,
            scale,
            dots: Vec::new(),
        };
        let mut bins = BTreeMap::new();
        for item in &view.instances {
            if let Some([x, y]) = map.project(item.position) {
                let bin = ((96. * x).round() as i32, (96. * y).round() as i32);
                bins.entry(bin).or_insert([0usize; 2])[usize::from(item.culled)] += 1;
            }
        }
        map.dots = bins
            .into_iter()
            .map(|((x, y), counts)| ([x as f32 / 96., y as f32 / 96.], counts))
            .collect();
        map
    }

    fn project(&self, p: [f32; 3]) -> Option<[f32; 2]> {
        let xy = point(p);
        let d = std::array::from_fn(|i| ((xy[i] - self.center[i]) / self.scale) as f32);
        d.iter().all(|v| v.is_finite()).then_some(d)
    }

    pub fn show(
        &self,
        ui: &mut Ui,
        size: egui::Vec2,
        view: &ViewVisibility,
        selected: Option<EntityId>,
    ) {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4., FIELD);
        let graph = Rect::from_min_max(rect.min + vec2(12., 28.), rect.max - vec2(12., 25.));
        let scale = graph.width().min(graph.height());
        let mut nearby = [0usize; 2];
        let screen = |[x, z]: [f32; 2]| graph.center() + vec2(x, z) * scale;
        if scale > 0. {
            for i in -2..=2 {
                let f = i as f32 / 4.;
                let stroke = Stroke::new(1., if i == 0 { BORDER } else { BAR });
                painter.line_segment([screen([f, -0.5]), screen([f, 0.5])], stroke);
                painter.line_segment([screen([-0.5, f]), screen([0.5, f])], stroke);
            }
            let radius = (scale / 72.).clamp(2.5, 4.);
            for &(p, [kept, culled]) in &self.dots {
                let pos = screen(p);
                if response.hover_pos().is_some_and(|x| pos.distance(x) <= 8.) {
                    nearby[0] += kept;
                    nearby[1] += culled;
                }
                let r = if kept + culled > 8 {
                    radius + 1.5
                } else {
                    radius
                };
                if kept > 0 {
                    painter.circle_filled(pos, r, GREEN);
                }
                if culled > 0 {
                    let a = r + 0.8;
                    painter
                        .line_segment([pos - vec2(a, a), pos + vec2(a, a)], Stroke::new(1.6, GOLD));
                    painter.line_segment(
                        [pos - vec2(a, -a), pos + vec2(a, -a)],
                        Stroke::new(1.6, GOLD),
                    );
                }
            }
            if let Some(p) = self.project(view.eye) {
                painter.rect_stroke(
                    Rect::from_center_size(screen(p), vec2(15., 15.)),
                    2.,
                    Stroke::new(2., BLUE),
                );
            }
            if let Some(p) = view
                .instances
                .iter()
                .find(|i| Some(i.entity) == selected)
                .and_then(|i| self.project(i.position))
            {
                painter.circle_stroke(screen(p), radius + 4., Stroke::new(1.5, INK));
            }
        }
        let label = |p: Pos2, align, text: &str, color| {
            painter.text(p, align, text, FontId::proportional(12.), color);
        };
        label(
            rect.left_top() + vec2(8., 4.),
            Align2::LEFT_TOP,
            "Top   X / Z",
            MUTED,
        );
        label(
            rect.right_top() + vec2(-8., 4.),
            Align2::RIGHT_TOP,
            "Camera",
            BLUE,
        );
        label(
            rect.left_bottom() + vec2(8., -4.),
            Align2::LEFT_BOTTOM,
            "Depth occlusion unavailable",
            MUTED,
        );
        let [x, y, z] = view.eye;
        let [kept, culled] = nearby;
        response.on_hover_ui(|ui| {
            if kept + culled > 0 {
                ui.strong(format!("Nearby    {kept} kept    {culled} culled"));
            }
            ui.label(format!("Camera   [{x:.2}, {y:.2}, {z:.2}]"));
            ui.label("Green dots are kept. Gold crosses are culled.");
            ui.label("The white ring marks the selection.");
        });
    }
}
