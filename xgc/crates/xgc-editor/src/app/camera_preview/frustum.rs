//! 视锥使用取景纹理的投影矩阵。线段先在编辑机的齐次裁剪空间裁切，
//! 两端落在屏幕外或一端在眼后时仍能画出可见部分。
use super::{egui, Mat4, Preview, Rect, BLUE};
use xgc_render::transform_point;

impl Preview {
    pub(in crate::app) fn frustum(&self, p: &egui::Painter, rect: Rect, view: Mat4) {
        let Some(pic) = &self.picture else { return };
        let lens = pic.lens;
        let project = |[x, y, z]: [f32; 3]| transform_point(view, [x, y, z, 1.]);
        let near = lens.plane(lens.near).map(project);
        let far = lens.plane(lens.far).map(project);
        let stroke = |a, b| crate::app::wire::stroke(p, rect, a, b, BLUE);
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
