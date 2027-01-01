//! 方向光正交投影的整层判空。只接受完整的多模型刚体范围。
//! 光源视锥的六个面之外，再测世界盒自身的轴。接触或无法确定时保留绘制。

use super::{Bounds, Mat4};
use crate::workers::CHUNK;
use std::ops::Range;

/// 分段顺序与投射体矩阵流一致，每个模型的尾段单独存放。
pub(crate) struct RigidCasters<'a> {
    pub(crate) scene: Bounds,
    pub(crate) groups: &'a [Vec<u32>],
    pub(crate) chunks: &'a [Bounds],
}

#[derive(Default)]
pub(super) struct Layer {
    pub(super) clear_only: bool,
    pub(super) slots: Vec<Range<u32>>,
    pub(super) culled: usize,
}

impl Layer {
    pub(super) fn reset(&mut self) {
        self.clear_only = false;
        self.slots.clear();
        self.culled = 0;
    }

    pub(super) fn prepare(
        &mut self,
        matrix: Mat4,
        rigid: &RigidCasters<'_>,
        mut capture: Option<&mut [usize]>,
    ) {
        if separated(matrix, rigid.scene) {
            self.clear_only = true;
            self.culled = rigid.groups.iter().map(Vec::len).sum();
            if let Some(counts) = capture {
                counts.iter_mut().for_each(|v| *v += 1);
            }
            return;
        }
        let mut first = 0;
        let mut chunks = rigid.chunks;
        for rows in rigid.groups {
            let (group, rest) = chunks.split_at(rows.len().div_ceil(CHUNK));
            chunks = rest;
            // 每模型只提交一个连续区间。两端之间的空隙仍按原序绘制，不额外上传索引。
            let visible = |bounds: &Bounds| !separated(matrix, *bounds);
            let range = if let Some(start) = group.iter().position(visible) {
                let tail = group[start + 1..]
                    .iter()
                    .rposition(visible)
                    .map_or(start + 1, |last| start + 2 + last);
                start * CHUNK..(tail * CHUNK).min(rows.len())
            } else {
                0..0
            };
            self.culled += rows.len() - range.len();
            if let Some(counts) = capture.as_deref_mut() {
                for &row in rows[..range.start].iter().chain(&rows[range.end..]) {
                    counts[row as usize] += 1;
                }
            }
            self.slots
                .push((first + range.start) as u32..(first + range.end) as u32);
            first += rows.len();
        }
        debug_assert!(chunks.is_empty());
        self.clear_only = self.culled == first;
    }
}

/// 在裁剪空间沿给定轴比较两个投影区间。矩阵和端点先升到 f64，
/// 再按 GPU 的 f32 精度把裁剪体向外扩，误差界使用相消前的绝对值。
pub(super) fn separated(matrix: Mat4, bounds: Bounds) -> bool {
    if matrix[3] != 0.
        || matrix[7] != 0.
        || matrix[11] != 0.
        || matrix[15] != 1.
        || !matrix.iter().all(|x| x.is_finite())
        || bounds.is_empty()
        || !bounds.min.iter().chain(&bounds.max).all(|x| x.is_finite())
    {
        return false;
    }
    let m = matrix.map(f64::from);
    let lo = bounds.min.map(f64::from);
    let hi = bounds.max.map(f64::from);
    let mut magnitude = 1.0_f64;
    for row in 0..3 {
        let mut sum = m[12 + row].abs();
        for j in 0..3 {
            sum += m[4 * j + row].abs() * lo[j].abs().max(hi[j].abs());
        }
        magnitude = magnitude.max(sum);
    }
    if magnitude >= f64::from(f32::MAX) / 2. {
        return false;
    }
    let margin = 64. * f64::from(f32::EPSILON) * magnitude;
    let column = |i: usize| [m[4 * i], m[4 * i + 1], m[4 * i + 2]];
    let axis = |i: usize| {
        let a = column((i + 1) % 3);
        let b = column((i + 2) % 3);
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // 对应世界轴在裁剪空间的法向是另两列的叉积。无需除以行列式。
    if dot(axis(0), column(0)) == 0. {
        return false;
    }
    let disjoint = |normal: [f64; 3]| {
        let mut min = dot(normal, column(3));
        let mut max = min;
        for j in 0..3 {
            let coefficient = dot(normal, column(j));
            let a = lo[j] * coefficient;
            let b = hi[j] * coefficient;
            min += a.min(b);
            max += a.max(b);
        }
        // WebGPU 的 XY 范围为 [-1,1]，Z 为 [0,1]，正交投影的 W 恒为 1。
        let xy = normal[0].abs() + normal[1].abs();
        let guard = margin * (xy + normal[2].abs());
        max < -xy + normal[2].min(0.) - guard || min > xy + normal[2].max(0.) + guard
    };
    !super::Frustum::new(matrix).intersects(&bounds) || (0..3).any(|i| disjoint(axis(i)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_model_keeps_one_span_and_capture_uses_original_indices() {
        let inside = slab(0.);
        let far = slab(20.);
        let groups = [
            (0..(CHUNK * 4 + 1) as u32).rev().collect::<Vec<_>>(),
            vec![(CHUNK * 4 + 1) as u32],
        ];
        let rigid = RigidCasters {
            scene: Bounds {
                min: inside.min,
                max: far.max,
            },
            groups: &groups,
            chunks: &[far, inside, far, inside, far, far],
        };
        let mut layer = Layer::default();
        let mut marked = vec![0; CHUNK * 4 + 2];
        layer.prepare(tilted(), &rigid, Some(&mut marked));
        let length = CHUNK as u32;
        let second = length * 4 + 1;
        assert_eq!(layer.slots, [length..4 * length, second..second]);
        assert!(!layer.clear_only);
        assert_eq!(layer.culled, CHUNK + 2);
        // 首模型为逆序。中间不可见的段也会随连续区间提交，不计作剔除。
        assert_eq!(marked.iter().sum::<usize>(), layer.culled);
        assert_eq!(marked[0], 1);
        assert!(marked[1..=3 * CHUNK].iter().all(|&v| v == 0));
        assert!(marked[3 * CHUNK + 1..].iter().all(|&v| v == 1));
        layer.reset();
        let rigid = RigidCasters {
            chunks: &[inside; 6],
            ..rigid
        };
        layer.prepare(tilted(), &rigid, None);
        assert_eq!(layer.slots, [0..second, second..second + 1]);
        assert_eq!(layer.culled, 0);
    }

    // X/Z 旋转 45°，光源 Z 压到 WebGPU 的 [0, 1]。
    fn tilted() -> Mat4 {
        let r = std::f32::consts::FRAC_1_SQRT_2;
        [
            r,
            0.,
            r * 0.5,
            0.,
            0.,
            1.,
            0.,
            0.,
            r,
            0.,
            -r * 0.5,
            0.,
            0.,
            0.,
            0.5,
            1.,
        ]
    }

    fn slab(z: f32) -> Bounds {
        Bounds {
            min: [-100., -1., z],
            max: [100., 1., z + 0.1],
        }
    }

    #[test]
    fn wide_slab_needs_the_world_axis_and_retains_contact() {
        let m = tilted();
        assert!(super::super::Frustum::new(m).intersects(&slab(3.)));
        assert!(separated(m, slab(3.)));
        assert!(separated(m, slab(-3.)));
        let edge = std::f32::consts::SQRT_2;
        assert!(!separated(m, slab(edge)));
        assert!(!separated(m, slab(edge + f32::EPSILON)));
        assert!(!separated(m, slab(-edge - 0.1)));
        assert!(!separated(m, slab(0.)));
    }

    #[test]
    fn every_box_containing_a_clip_sample_survives_a_change_of_origin() {
        for shift in [0., 1024., -65536., 131072.] {
            let mut m = tilted();
            m[12] = -m[8] * shift;
            m[14] = 0.5 - m[10] * shift;
            for x in -5..=5 {
                for z in -5..=5 {
                    let r = std::f32::consts::FRAC_1_SQRT_2 / 5.;
                    let p = [(x + z) as f32 * r, 1., (x - z) as f32 * r + shift];
                    assert!(!separated(m, Bounds { min: p, max: p }));
                }
            }
            assert!(separated(m, slab(shift + 32.)));
        }
    }

    #[test]
    fn incomplete_or_non_affine_inputs_do_not_suppress_draws() {
        for (index, value) in [
            (0, f32::NAN),
            (3, 0.01),
            (5, 0.),
            (15, 0.),
            (10, f32::INFINITY),
        ] {
            let mut m = tilted();
            m[index] = value;
            assert!(!separated(m, slab(100.)));
        }
        assert!(!separated(tilted(), Bounds::EMPTY));
        assert!(!separated(tilted(), slab(f32::NAN)));
    }
}
