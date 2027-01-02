//! 视锥在齐次坐标下裁剪。相机背后的端点和越过屏幕两侧的边也参与求交。
use super::Lens;
use xgc_render::{transform_point, Mat4};

pub type Edge = [[f32; 2]; 2];

/// WGPU 深度范围为 0..w。先求线段的可见参数区间，再做透视除法。
pub fn clip(a: [f32; 4], b: [f32; 4]) -> Option<Edge> {
    let planes = |[x, y, z, w]: [f32; 4]| [w + x, w - x, w + y, w - y, z, w - z];
    let (mut lo, mut hi) = (0f32, 1f32);
    for (s, e) in planes(a).into_iter().zip(planes(b)) {
        if !s.is_finite() || !e.is_finite() || (s < 0. && e < 0.) {
            return None;
        }
        if s < 0. {
            lo = lo.max(s / (s - e));
        }
        if e < 0. {
            hi = hi.min(s / (s - e));
        }
        if hi < lo {
            return None;
        }
    }
    let point = |t: f32| {
        let at = |k: usize| a[k] * (1. - t) + b[k] * t;
        let w = at(3);
        if w <= 0. || !w.is_finite() {
            return None;
        }
        let p = [0.5 + 0.5 * at(0) / w, 0.5 - 0.5 * at(1) / w];
        p.iter()
            .all(|x| x.is_finite())
            .then(|| p.map(|x| x.clamp(0., 1.)))
    };
    Some([point(lo)?, point(hi)?])
}

pub fn frustum(lens: Lens, view: Mat4, out: &mut Vec<Edge>) {
    let project = |[x, y, z]: [f32; 3]| transform_point(view, [x, y, z, 1.]);
    let near = lens.plane(lens.near).map(project);
    let far = lens.plane(lens.far).map(project);
    let mut stroke = |a, b| {
        if let Some(pair) = clip(a, b) {
            out.push(pair)
        }
    };
    for i in 0..4 {
        let next = (i + 1) % 4;
        stroke(near[i], near[next]);
        stroke(far[i], far[next]);
        stroke(near[i], far[i]);
    }
    // 方向框和顶部三角仅辅助辨认朝向，不改变实际近远裁剪面。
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
