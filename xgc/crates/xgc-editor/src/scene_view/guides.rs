//! 角轴命中和绘制使用相同的投影。网格线在世界原点对齐吸附步长。
use super::Orbit;
use xgc_render::{transform_point, Mat4};

pub(crate) struct Compass {
    pub center: [f32; 2],
    pub points: [[f32; 2]; 3],
}

impl Compass {
    pub(crate) fn contains(&self, [x, y]: [f32; 2]) -> bool {
        (x - self.center[0]).hypot(y - self.center[1]) <= 48.
    }

    pub(crate) fn axes(&self) -> impl Iterator<Item = (usize, [f32; 2])> {
        self.points
            .into_iter()
            .enumerate()
            .filter(|(_, v)| v[0].hypot(v[1]) >= 15.)
    }

    pub(crate) fn target(&self, [x, y]: [f32; 2]) -> Option<(usize, f32)> {
        let mut best = None;
        let mut limit = 13.;
        for (i, v) in self.axes() {
            for sign in [1., -1.] {
                let distance =
                    (x - (self.center[0] + v[0] * sign)).hypot(y - (self.center[1] + v[1] * sign));
                if distance < limit {
                    limit = distance;
                    best = Some((i, sign));
                }
            }
        }
        best
    }
}

impl Orbit {
    pub(crate) fn compass(&self, [x, y]: [f32; 2], [w, h]: [f32; 2]) -> Option<Compass> {
        if w < 160. || h < 132. || ![x, y, w, h].iter().all(|n| n.is_finite()) {
            return None;
        }
        let [right, up, _] = self.axes();
        Some(Compass {
            center: [x + 54., y + h - 54.],
            points: std::array::from_fn(|i| [right[i] * 35., -up[i] * 35.]),
        })
    }

    pub(crate) fn grid_lines(
        &self,
        [width, height]: [f32; 2],
        view: Mat4,
        step: f32,
        mut line: impl FnMut(usize, f32, [f32; 4], [f32; 4]),
    ) {
        if !self.grid.visible
            || ![width, height, step]
                .iter()
                .all(|v| v.is_finite() && *v > 0.)
        {
            return;
        }
        let back = self.axes()[2];
        let n = self.grid.normal.unwrap_or_else(|| {
            if self.pose.ortho {
                (0..3)
                    .max_by(|&i, &j| back[i].abs().total_cmp(&back[j].abs()))
                    .unwrap()
            } else {
                1
            }
        });
        let units = self.pose.radius * 2. * (self.pose.fov * 0.5).tan() / height.max(1.);
        let spacing = step * 2_f32.powf((units * 16. / step).log2().ceil().max(0.));
        let range = ((width.max(height) * units / spacing).ceil() as i32).clamp(8, 120);
        for (along, across) in [((n + 1) % 3, (n + 2) % 3), ((n + 2) % 3, (n + 1) % 3)] {
            let mid = (self.pose.center[across] / spacing).round();
            let offset = (self.pose.center[along] / spacing).round();
            for k in -range..=range {
                let index = mid + k as f32;
                let [a, b] = [-1., 1.].map(|sign| {
                    let mut pos = [0., 0., 0., 1.];
                    pos[across] = index * spacing;
                    pos[along] = (offset + sign * range as f32) * spacing;
                    transform_point(view, pos)
                });

                line(along, index, a, b);
            }
        }
    }
}
