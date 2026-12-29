//! 视锥使用取景纹理的投影矩阵。线段先在编辑机的齐次裁剪空间裁切，
//! 两端落在屏幕外或一端在眼后时仍能画出可见部分。
use super::{egui, pos2, Lens, Mat4, Preview, Rect, BLUE};
use xgc_render::transform_point;

impl Lens {
    fn plane(self, depth: f32) -> [[f32; 3]; 4] {
        let (matrix, eye) = self.view;
        // 透视矩阵前两行分别为右、上方向乘以各轴焦距。取倒数得到单位深度的半宽和半高。
        // 避免远裁剪面很远时反投影 z=1 引起的齐次除零。
        let axis = |row: usize| {
            let v = [matrix[row], matrix[row + 4], matrix[row + 8]];
            let sq = v.iter().map(|x| x * x).sum::<f32>();
            v.map(|x| x / sq)
        };
        let (right, up, forward) = (axis(0), axis(1), self.forward());
        [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y)| {
            std::array::from_fn(|i| eye[i] + depth * (forward[i] + right[i] * x + up[i] * y))
        })
    }
}

fn line(a: [f32; 4], b: [f32; 4], rect: Rect) -> Option<[egui::Pos2; 2]> {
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

impl Preview {
    pub(in crate::app) fn frustum(&self, p: &egui::Painter, rect: Rect, view: Mat4) {
        let Some(pic) = &self.picture else { return };
        let lens = pic.lens;
        let project = |[x, y, z]: [f32; 3]| transform_point(view, [x, y, z, 1.]);
        let near = lens.plane(lens.near).map(project);
        let far = lens.plane(lens.far).map(project);
        let stroke = |a, b| {
            if let Some(pair) = line(a, b, rect) {
                p.line_segment(
                    pair,
                    egui::Stroke::new(2.5, egui::Color32::from_black_alpha(120)),
                );
                p.line_segment(pair, egui::Stroke::new(1.25, BLUE));
            }
        };
        for i in 0..4 {
            let next = (i + 1) % 4;
            stroke(near[i], near[next]);
            stroke(far[i], far[next]);
            stroke(near[i], far[i]);
        }
        // 近面可能只有几个像素。侧看时用带上方向三角的线框表示镜头，保留两端的真实裁剪边。
        let depth = project(lens.view.1)[3] * 0.18;
        if depth > lens.near * 2. && depth < lens.far * 0.5 {
            let frame = lens.plane(depth);
            let point = |x: f32, y: f32| {
                project(std::array::from_fn(|i| {
                    frame[0][i] + (frame[1][i] - frame[0][i]) * x + (frame[3][i] - frame[0][i]) * y
                }))
            };
            let edges = frame.map(project);
            for i in 0..4 {
                stroke(edges[i], edges[(i + 1) % 4]);
            }
            let tip = point(0.5, 1.18);
            stroke(point(0.38, 1.), tip);
            stroke(point(0.62, 1.), tip);
        }
    }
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
