//! 把相机可见的接影范围投到方向光图上。只限制光平面，不以相机裁掉画外投射体。
use super::{Bounds, Clip, Mat4, Volume, ALL};

#[derive(Clone, Copy)]
pub(crate) struct ReceiverView {
    pub(crate) camera: Mat4,
    pub(crate) size: u32,
    pub(crate) softness: f32,
}

pub(super) struct Projected<'a> {
    light: &'a Volume,
    planes: [[f32; 4]; 4],
}

const SHIFT: usize = 9;

impl ReceiverView {
    pub(super) fn project<'a>(
        self,
        matrix: Mat4,
        scene: &Bounds,
        light: &'a Volume,
    ) -> Option<Projected<'a>> {
        if self.size == 0
            || !self.softness.is_finite()
            || !self.camera.iter().all(|x| x.is_finite())
        {
            return None;
        }
        // 选光投影 XY 的最大二阶子式。正交光的主轴即被消去的世界轴 k。
        let u = [0, 4, 8].map(|n| f64::from(matrix[n]));
        let v = [1, 5, 9].map(|n| f64::from(matrix[n]));
        let minors = [0, 1, 2].map(|k| {
            let (i, j) = ((k + 1) % 3, (k + 2) % 3);
            u[i] * v[j] - u[j] * v[i]
        });
        let k = (0..3).max_by(|&a, &b| minors[a].abs().total_cmp(&minors[b].abs()))?;
        let det = minors[k];
        if det == 0. {
            return None;
        }
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        let camera = super::super::Frustum::new(self.camera);
        // 采样中心、双线性相邻点和光栅取整。软阴影还需覆盖搜索盘和最大 24 纹素半影。
        let extra = if self.softness > 0. {
            (2. + 8. * f64::from(self.softness)).max(24.)
        } else {
            0.
        };
        let footprint = 2. * (extra + 2.) / f64::from(self.size)
            - 8. * f64::from(light.frustum.outside_threshold(scene));
        let guard = -8. * f64::from(camera.outside_threshold(scene));
        let mut planes = [[0.; 4]; 4];
        for (out, side) in planes.iter_mut().zip(camera.planes) {
            // 对接影点 R，相机侧面 p(R) >= 0。两点的光平面坐标在核内时，
            // p(R) <= a*u(C) + b*v(C) + max(c*R[k]) + 偏移与误差。
            // u/v 只取线性部，平移在两点相减时抵消。投射点 C 沿光向可任意远。
            let mut p = side.map(f64::from);
            let a = (p[i] * v[j] - p[j] * v[i]) / det;
            let b = (u[i] * p[j] - u[j] * p[i]) / det;
            let along = a * u[k] + b * v[k];
            let c = p[k] - along;
            p[k] = along;
            p[3] += (c * f64::from(scene.min[k])).max(c * f64::from(scene.max[k]))
                + (a.abs() + b.abs()) * footprint
                + guard;
            *out = p.map(|x| x as f32);
            if !out.iter().all(|x| x.is_finite()) {
                return None;
            }
        }
        Some(Projected { light, planes })
    }
}

impl Clip for Projected<'_> {
    const MASK: u16 = ALL | (15 << SHIFT);
    const LOCAL: bool = false;

    fn classify<const COARSE: bool>(&self, bounds: &Bounds, mask: u16) -> Option<u16> {
        let mut mask = self.light.classify::<COARSE>(bounds, mask & ALL)? | (mask & !ALL);
        let mut sides = mask >> SHIFT;
        while sides != 0 {
            let axis = sides.trailing_zeros() as usize;
            sides &= sides - 1;
            let side = &self.planes[axis];
            if super::super::Frustum::support::<true>(side, bounds) < 0. {
                return None;
            }
            if COARSE && super::super::Frustum::support::<false>(side, bounds) >= 0. {
                mask &= !(1 << (SHIFT + axis));
            }
        }
        Some(mask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::IDENTITY;
    use crate::visibility::cascade::volume;

    fn view() -> ReceiverView {
        ReceiverView {
            camera: IDENTITY,
            size: 1024,
            softness: 0.,
        }
    }

    #[test]
    fn keeps_offscreen_caster_and_excludes_only_disjoint_light_footprints() {
        let scene = Bounds {
            min: [-4., -1., 0.],
            max: [4., 1., 0.8],
        };
        let mut m = IDENTITY;
        // 让光投影保留 X 约束，消去较薄的 Z 轴。
        m[0] = 0.5;
        m[8] = 0.4;
        let light = volume(m, scene).unwrap();
        let visible = view().project(m, &scene, &light).unwrap();
        let point = |x, z| Bounds {
            min: [x, 0., z],
            max: [x, 0., z],
        };
        let caster = point(1.3, 0.1);
        // 画外点 (1.3,0,0.1) 的投影与屏内接影点 (0.82,0,0.7) 重合。
        assert!(!crate::visibility::Frustum::new(IDENTITY).intersects(&caster));
        assert!(visible
            .classify::<false>(&caster, Projected::MASK)
            .is_some());
        let outside = point(1.8, 0.2);
        assert!(!light.disjoint(&outside));
        assert!(visible
            .classify::<false>(&outside, Projected::MASK)
            .is_none());
    }

    #[test]
    fn covers_pcf_pcss_and_invalid_camera_inputs() {
        let scene = Bounds {
            min: [-3., -2., 0.],
            max: [3., 2., 1.],
        };
        let mut m = IDENTITY;
        m[0] = 0.5;
        let light = volume(m, scene).unwrap();
        let keeps = |softness, texels: f32| {
            let view = ReceiverView { softness, ..view() };
            let clip = view.project(m, &scene, &light).unwrap();
            let p = [1. + texels * 4. / 1024., 0., 0.5];
            clip.classify::<false>(&Bounds { min: p, max: p }, Projected::MASK)
                .is_some()
        };
        assert!(keeps(0., 1.));
        assert!(!keeps(0., 4.));
        assert!(keeps(0.01, 24.));
        assert!(keeps(6., 50.));
        assert!(!keeps(6., 60.));
        for input in [
            ReceiverView { size: 0, ..view() },
            ReceiverView {
                softness: f32::NAN,
                ..view()
            },
            ReceiverView {
                camera: [f32::INFINITY; 16],
                ..view()
            },
        ] {
            assert!(input.project(m, &scene, &light).is_none());
        }
    }

    #[test]
    fn all_light_axes_keep_receivers_and_their_projected_neighbors() {
        use crate::camera::{look_at_rh, mul, orthographic_rh, translate_input};
        for dir in [
            [-1., 0.3, 0.4],
            [0.2, 1., 0.2],
            [0., 0., 1.],
            [0.6, -0.8, -0.8],
        ] {
            let light = mul(
                orthographic_rh(-12., 12., -12., 12., -16., 16.),
                look_at_rh([0.; 3], dir, [0., 1., 0.]),
            );
            for delta in [0., 4096., -8192.] {
                let shift = [delta, 0., -delta];
                let position = |v: [f32; 3]| std::array::from_fn(|i| v[i] + shift[i] as f32);
                let scene = Bounds {
                    min: position([-6.; 3]),
                    max: position([6.; 3]),
                };
                let camera = translate_input(IDENTITY, shift.map(|x| -x));
                let m = translate_input(light, shift.map(|x| -x));
                let full = volume(m, scene).unwrap();
                let projection = ReceiverView { camera, ..view() }
                    .project(m, &scene, &full)
                    .unwrap();
                let mask = projection
                    .classify::<true>(&scene, Projected::MASK)
                    .unwrap();
                for side in [-1., 1.] {
                    for x in -8..=8 {
                        for dist in [0., 1., 3.5] {
                            let receiver = [x as f32 / 8., side, 0.5];
                            let p = position(std::array::from_fn(|j| receiver[j] + dist * dir[j]));
                            let b = Bounds { min: p, max: p };
                            assert!(projection.classify::<false>(&b, mask).is_some());
                        }
                    }
                }
            }
        }
    }
}
