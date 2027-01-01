//! 方向光正交投影的分组判空。沿模型原顺序合并连续区间，只有内部存在空洞才写入索引。

use super::{Bounds, Mat4};
use std::ops::Range;

/// 并行任务内的小组不能跨越任务或模型边界。
pub(crate) const CASTER_GROUP: usize = 8;
const _: () = assert!(crate::workers::CHUNK % CASTER_GROUP == 0);

pub(crate) struct RigidCasters<'a> {
    pub(crate) scene: Bounds,
    pub(crate) groups: &'a [Vec<u32>],
    pub(crate) chunks: &'a [Bounds],
}

#[derive(Default)]
pub(super) struct Layer {
    pub(super) clear_only: bool,
    // 每模型一次绘制，区间引用实际绑定的实例索引。
    pub(super) slots: Vec<Range<u32>>,
    // 非空时按此处的原始矩阵槽号生成连续索引缓冲。
    pub(super) runs: Vec<Range<u32>>,
    pub(super) culled: usize,
}

impl Layer {
    pub(super) fn reset(&mut self) {
        self.clear_only = false;
        self.slots.clear();
        self.runs.clear();
        self.culled = 0;
    }

    pub(super) fn prepare(
        &mut self,
        matrix: Mat4,
        rigid: &RigidCasters<'_>,
        mut capture: Option<&mut [usize]>,
    ) {
        let Some(disjoint) = volume(matrix, rigid.scene) else {
            return;
        };
        if disjoint(&rigid.scene) {
            self.clear_only = true;
            self.culled = rigid.groups.iter().map(Vec::len).sum();
            if let Some(counts) = capture {
                counts.iter_mut().for_each(|v| *v += 1);
            }
            return;
        }
        let mut first = 0;
        let mut kept = 0;
        let mut chunks = rigid.chunks;
        for rows in rigid.groups {
            let (group, rest) = chunks.split_at(rows.len().div_ceil(CASTER_GROUP));
            chunks = rest;
            let begin = kept;
            let mut start = None;
            for (i, bounds) in group.iter().enumerate() {
                let offset = i * CASTER_GROUP;
                if disjoint(bounds) {
                    if let Some(a) = start.take() {
                        self.runs.push(a..first + offset as u32);
                    }
                    if let Some(counts) = capture.as_deref_mut() {
                        for &row in &rows[offset..(offset + CASTER_GROUP).min(rows.len())] {
                            counts[row as usize] += 1;
                        }
                    }
                } else {
                    start.get_or_insert(first + offset as u32);
                    kept += CASTER_GROUP.min(rows.len() - offset) as u32;
                }
            }
            if let Some(a) = start {
                self.runs.push(a..first + rows.len() as u32);
            } else if kept == begin {
                // 全空模型仍占据对应的批次序号。
                self.runs.push(first..first);
            }
            self.slots.push(begin..kept);
            first += rows.len() as u32;
        }
        debug_assert!(chunks.is_empty());
        self.clear_only = kept == 0;
        self.culled = (first - kept) as usize;
        if self.runs.len() == self.slots.len() {
            // 各模型至多一段。直接借用顺序索引，不分配或写入设备缓冲。
            std::mem::swap(&mut self.slots, &mut self.runs);
            self.runs.clear();
        }
    }
}

/// 先用完整场景估计矩阵相消前的误差上界。每级只计算一次裁剪面和世界轴，
/// 分组与整层沿用同一保守余量。只接受完成有限仿射拟合的子盒。
fn volume(matrix: Mat4, scene: Bounds) -> Option<impl Fn(&Bounds) -> bool> {
    if matrix[3] != 0.
        || matrix[7] != 0.
        || matrix[11] != 0.
        || matrix[15] != 1.
        || !matrix.iter().all(|x| x.is_finite())
        || scene.is_empty()
        || !scene.min.iter().chain(&scene.max).all(|x| x.is_finite())
    {
        return None;
    }
    let m = matrix.map(f64::from);
    let mut magnitude = 1.0_f64;
    for row in 0..3 {
        let mut sum = m[12 + row].abs();
        for j in 0..3 {
            let extent = scene.min[j].abs().max(scene.max[j].abs());
            sum += m[4 * j + row].abs() * f64::from(extent);
        }
        magnitude = magnitude.max(sum);
    }
    if magnitude >= f64::from(f32::MAX) / 2. {
        return None;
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
    if dot(axis(0), column(0)) == 0. {
        return None;
    }
    // 同世界轴正交的两个变换列叉乘，得到裁剪空间法向。保留非主轴上的浮点残差。
    let axes = [0, 1, 2].map(|i| {
        let n = axis(i);
        let xy = n[0].abs() + n[1].abs();
        let guard = margin * (xy + n[2].abs());
        let lo = -xy + n[2].min(0.) - guard;
        let hi = xy + n[2].max(0.) + guard;
        (
            [0, 1, 2].map(|j| dot(n, column(j))),
            dot(n, column(3)),
            lo,
            hi,
        )
    });
    let frustum = super::Frustum::new(matrix);
    Some(move |bounds: &Bounds| {
        !frustum.intersects(bounds)
            || axes.iter().any(|&(coeff, base, lo, hi)| {
                let mut min = base;
                let mut max = base;
                for (j, c) in coeff.into_iter().enumerate() {
                    let a = f64::from(bounds.min[j]) * c;
                    let b = f64::from(bounds.max[j]) * c;
                    min += a.min(b);
                    max += a.max(b);
                }
                max < lo || min > hi
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn separated(matrix: Mat4, bounds: Bounds) -> bool {
        volume(matrix, bounds).is_some_and(|test| test(&bounds))
    }

    #[test]
    fn gaps_keep_original_indices_and_empty_models_do_not_shift_following_slots() {
        let inside = slab(0.);
        let far = slab(20.);
        let n = (CASTER_GROUP * 4 + 1) as u32;
        let groups = [
            (0..n).rev().collect::<Vec<_>>(),
            vec![n],
            vec![n + 1, n + 2],
        ];
        let rigid = RigidCasters {
            scene: Bounds {
                min: inside.min,
                max: far.max,
            },
            groups: &groups,
            chunks: &[far, inside, far, inside, far, far, inside],
        };
        let mut layer = Layer::default();
        let mut marked = vec![0; n as usize + 3];
        layer.prepare(tilted(), &rigid, Some(&mut marked));
        let k = CASTER_GROUP as u32;
        assert_eq!(layer.slots, [0..2 * k, 2 * k..2 * k, 2 * k..2 * k + 2]);
        assert_eq!(layer.runs, [k..2 * k, 3 * k..4 * k, n..n, n + 1..n + 3]);
        assert_eq!(layer.culled, CASTER_GROUP * 2 + 2);
        assert_eq!(marked.iter().sum::<usize>(), layer.culled);
        for (i, row) in groups[0].iter().enumerate() {
            assert_eq!(
                marked[*row as usize],
                usize::from((i / CASTER_GROUP) % 2 == 0)
            );
        }
        assert_eq!(&marked[n as usize..], [1, 0, 0]);
        layer.reset();
        let rigid = RigidCasters {
            chunks: &[far, inside, inside, inside, far, far, inside],
            ..rigid
        };
        layer.prepare(tilted(), &rigid, None);
        assert!(layer.runs.is_empty());
        assert_eq!(layer.slots, [k..4 * k, n..n, n + 1..n + 3]);
        assert_eq!(layer.culled, CASTER_GROUP + 2);
        layer.reset();
        let rigid = RigidCasters {
            chunks: &[inside; 7],
            ..rigid
        };
        layer.prepare(tilted(), &rigid, None);
        assert_eq!(layer.slots, [0..n, n..n + 1, n + 1..n + 3]);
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
