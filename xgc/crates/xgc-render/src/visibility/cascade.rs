//! 相机与方向光各自筛选刚体，沿模型原顺序合并连续区间，只有内部存在空洞才写入索引。

use super::{Bounds, Mat4};
use std::ops::Range;

mod receivers;
pub(crate) use receivers::ReceiverView;

/// 并行任务内的小组不能跨越任务或模型边界。
pub(crate) const CASTER_GROUP: usize = 8;
const _: () = assert!(crate::workers::CHUNK % CASTER_GROUP == 0);

#[derive(Clone, Copy)]
pub(crate) struct RigidCasters<'a> {
    pub(crate) scene: Bounds,
    pub(crate) groups: &'a [Vec<u32>],
    pub(crate) chunks: &'a [Bounds],
}

// 每个打包任务对应一个大段。交错模型中减少重复测试的大盒，边界仍下探到 32 项和 8 项。
const SPAN: usize = crate::workers::CHUNK / CASTER_GROUP;
const BRANCH: usize = 32 / CASTER_GROUP;
const _: () = assert!(SPAN % BRANCH == 0);

fn enclose(children: &[Bounds]) -> Bounds {
    let mut bounds = children[0];
    for part in &children[1..] {
        super::include_finite(&mut bounds, part);
    }
    bounds
}

pub(super) fn collect_spans(rigid: &RigidCasters<'_>, output: &mut Vec<Bounds>) {
    output.clear();
    let mut chunks = rigid.chunks;
    for rows in rigid.groups {
        let (group, rest) = chunks.split_at(rows.len().div_ceil(CASTER_GROUP));
        chunks = rest;
        // 一段写成大盒紧跟若干小盒。四级共用，复用现有的模型顺序和 8 项底层盒。
        for segment in group.chunks(SPAN) {
            let index = output.len();
            output.push(Bounds::EMPTY);
            output.extend(segment.chunks(BRANCH).map(enclose));
            output[index] = enclose(&output[index + 1..]);
        }
    }
    debug_assert!(chunks.is_empty());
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
        spans: &[Bounds],
        capture: Option<&mut [usize]>,
        receivers: Option<ReceiverView>,
    ) {
        if let Some(clip) = volume(matrix, rigid.scene) {
            if let Some(prism) = receivers.and_then(|v| v.project(matrix, &rigid.scene, &clip)) {
                self.select(&prism, rigid, spans, capture);
            } else {
                self.select(&clip, rigid, spans, capture);
            }
        }
    }

    pub(super) fn camera(
        &mut self,
        matrix: Mat4,
        rigid: &RigidCasters<'_>,
        spans: &[Bounds],
        capture: Option<&mut [usize]>,
    ) {
        if matrix.iter().all(|x| x.is_finite()) {
            self.select(&super::Frustum::new(matrix), rigid, spans, capture);
        }
    }

    fn select<V: Clip>(
        &mut self,
        volume: &V,
        rigid: &RigidCasters<'_>,
        mut spans: &[Bounds],
        mut capture: Option<&mut [usize]>,
    ) {
        let Some(scene_mask) = volume.classify::<true>(&rigid.scene, V::MASK) else {
            if V::LOCAL {
                self.slots.resize(rigid.groups.len(), 0..0);
            }
            self.clear_only = true;
            self.culled = rigid.groups.iter().map(Vec::len).sum();
            if let Some(counts) = capture {
                counts.iter_mut().for_each(|v| *v += 1);
            }
            return;
        };
        let mut first = 0;
        let mut kept = 0;
        let mut chunks = rigid.chunks;
        for rows in rigid.groups {
            let (group, rest) = chunks.split_at(rows.len().div_ceil(CASTER_GROUP));
            chunks = rest;
            // 投影矩阵共用一张表，主通道的实例数据则按模型分别绑定。
            let base = if V::LOCAL { 0 } else { first };
            let begin = kept;
            let mut start = None;
            let mut visit = |offset: usize, count: usize, skip: bool| {
                let len = count.min(rows.len() - offset);
                if skip {
                    if let Some(a) = start.take() {
                        self.runs.push(a..base + offset as u32);
                    }
                    if let Some(counts) = capture.as_deref_mut() {
                        for &row in &rows[offset..offset + len] {
                            counts[row as usize] += 1;
                        }
                    }
                } else {
                    start.get_or_insert(base + offset as u32);
                    kept += len as u32;
                }
            };
            for (i, children) in group.chunks(SPAN).enumerate() {
                let offset = i * SPAN * CASTER_GROUP;
                let (segment, rest) = spans.split_at(1 + children.len().div_ceil(BRANCH));
                spans = rest;
                let cover = volume.classify::<true>(&segment[0], scene_mask);
                let Some(segment_mask) = cover.filter(|&mask| mask != 0) else {
                    visit(offset, SPAN * CASTER_GROUP, cover.is_none());
                    continue;
                };
                for (j, block) in children.chunks(BRANCH).enumerate() {
                    let begin = offset + j * BRANCH * CASTER_GROUP;
                    let cover = volume.classify::<true>(&segment[1 + j], segment_mask);
                    let Some(block_mask) = cover.filter(|&mask| mask != 0) else {
                        visit(begin, BRANCH * CASTER_GROUP, cover.is_none());
                        continue;
                    };
                    for (k, child) in block.iter().enumerate() {
                        visit(
                            begin + k * CASTER_GROUP,
                            CASTER_GROUP,
                            volume.classify::<false>(child, block_mask).is_none(),
                        );
                    }
                }
            }
            if let Some(a) = start {
                self.runs.push(a..base + rows.len() as u32);
            } else if kept == begin {
                // 全空模型仍占据对应的批次序号。
                self.runs.push(base..base);
            }
            self.slots.push(begin..kept);
            first += rows.len() as u32;
        }
        debug_assert!(chunks.is_empty() && spans.is_empty());
        self.clear_only = kept == 0;
        self.culled = (first - kept) as usize;
        if self.runs.len() == self.slots.len() {
            // 各模型至多一段。直接借用顺序索引，不分配或写入设备缓冲。
            std::mem::swap(&mut self.slots, &mut self.runs);
            self.runs.clear();
        }
    }
}

const PLANES: u16 = (1 << 6) - 1;
const ALL: u16 = (1 << 9) - 1;

struct Axis {
    coeff: [f64; 3],
    base: f64,
    lo: f64,
    hi: f64,
}

struct Volume {
    frustum: super::Frustum,
    axes: [Axis; 3],
}

trait Clip {
    const MASK: u16;
    const LOCAL: bool;
    fn classify<const COARSE: bool>(&self, bounds: &Bounds, mask: u16) -> Option<u16>;
}

impl Clip for super::Frustum {
    const MASK: u16 = PLANES;
    const LOCAL: bool = true;

    // None 表示严格分离。父盒完全落入的半空间或轴区间也包含全部子盒，
    // 仅将尚未证实的位传给下层。判外仍然逐盒使用原有的保守余量。
    fn classify<const COARSE: bool>(&self, bounds: &Bounds, mut mask: u16) -> Option<u16> {
        let mut planes = mask & PLANES;
        if planes != 0 {
            let threshold = self.outside_threshold(bounds);
            while planes != 0 {
                let index = planes.trailing_zeros() as usize;
                planes &= planes - 1;
                let plane = &self.planes[index];
                if super::Frustum::support::<true>(plane, bounds) < threshold {
                    return None;
                }
                if COARSE && super::Frustum::support::<false>(plane, bounds) >= 0. {
                    mask &= !(1 << index);
                }
            }
        }
        Some(mask)
    }
}

impl Clip for Volume {
    const MASK: u16 = ALL;
    const LOCAL: bool = false;

    fn classify<const COARSE: bool>(&self, bounds: &Bounds, mask: u16) -> Option<u16> {
        let mut mask = self.frustum.classify::<COARSE>(bounds, mask)?;
        let mut axes = mask >> 6;
        while axes != 0 {
            let index = axes.trailing_zeros() as usize;
            axes &= axes - 1;
            let axis = &self.axes[index];
            let mut min = axis.base;
            let mut max = axis.base;
            for (j, c) in axis.coeff.into_iter().enumerate() {
                let (a, b) = if c < 0.0 {
                    (bounds.max[j], bounds.min[j])
                } else {
                    (bounds.min[j], bounds.max[j])
                };
                min += f64::from(a) * c;
                max += f64::from(b) * c;
            }
            if max < axis.lo || min > axis.hi {
                return None;
            }
            if COARSE && min >= axis.lo && max <= axis.hi {
                mask &= !(1 << (6 + index));
            }
        }
        Some(mask)
    }
}
#[cfg(test)]
impl Volume {
    fn disjoint(&self, bounds: &Bounds) -> bool {
        self.classify::<false>(bounds, ALL).is_none()
    }
}

/// 先用完整场景估计矩阵相消前的误差上界。每级只计算一次裁剪面和世界轴，
/// 分组与整层沿用同一保守余量。只接受完成有限仿射拟合的子盒。
fn volume(matrix: Mat4, scene: Bounds) -> Option<Volume> {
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
        Axis {
            coeff: [0, 1, 2].map(|j| dot(n, column(j))),
            base: dot(n, column(3)),
            lo,
            hi,
        }
    });
    Some(Volume {
        frustum: super::Frustum::new(matrix),
        axes,
    })
}

#[cfg(test)]
mod coverage;

#[cfg(test)]
mod tests {
    use super::*;

    fn separated(matrix: Mat4, bounds: Bounds) -> bool {
        volume(matrix, bounds).is_some_and(|test| test.disjoint(&bounds))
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
        let mut spans = Vec::new();
        collect_spans(&rigid, &mut spans);
        layer.prepare(tilted(), &rigid, &spans, Some(&mut marked), None);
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
        collect_spans(&rigid, &mut spans);
        layer.prepare(tilted(), &rigid, &spans, None, None);
        assert!(layer.runs.is_empty());
        assert_eq!(layer.slots, [k..4 * k, n..n, n + 1..n + 3]);
        assert_eq!(layer.culled, CASTER_GROUP + 2);
        layer.reset();
        let rigid = RigidCasters {
            chunks: &[inside; 7],
            ..rigid
        };
        collect_spans(&rigid, &mut spans);
        layer.prepare(tilted(), &rigid, &spans, None, None);
        assert_eq!(layer.slots, [0..n, n..n + 1, n + 1..n + 3]);
        assert_eq!(layer.culled, 0);
    }

    #[test]
    fn shared_spans_preserve_every_leaf_slot_after_motion_and_origin_changes() {
        // 模型尾段不对齐，行号逆序。跨任务后仍按矩阵槽升序比较每层保留和跳过的集合。
        let mut n = 0;
        let groups: Vec<Vec<u32>> = [
            1, 7, 8, 9, 31, 32, 33, 255, 256, 257, 1023, 1024, 1025, 1031, 2055, 771, 2,
        ]
        .into_iter()
        .map(|len| {
            let rows = (n..n + len).rev().collect();
            n += len;
            rows
        })
        .collect();
        let mut spans = Vec::new();
        let mut layer = Layer::default();
        for shift in [0., 131072., -65536.] {
            for step in 0..4 {
                let mut scene = Bounds::EMPTY;
                let mut chunks = Vec::new();
                for group in &groups {
                    for (i, _) in group.chunks(CASTER_GROUP).enumerate() {
                        let z = match (i / 32 + step) % 4 {
                            0 => 0.,
                            1 => 10.,
                            2 => {
                                if i % 4 == 0 {
                                    -6.
                                } else {
                                    0.
                                }
                            }
                            _ => std::f32::consts::SQRT_2,
                        } + shift;
                        let bounds = Bounds {
                            min: [-0.05, -0.05, z],
                            max: [0.05, 0.05, z + 0.05],
                        };
                        scene.union_point(bounds.min);
                        scene.union_point(bounds.max);
                        chunks.push(bounds);
                    }
                }
                let rigid = RigidCasters {
                    scene,
                    groups: &groups,
                    chunks: &chunks,
                };
                collect_spans(&rigid, &mut spans);
                for delta in [0., 0.7, -3., 20.] {
                    let mut m = tilted();
                    m[12] = -m[8] * (shift + delta);
                    m[14] = 0.5 - m[10] * (shift + delta);
                    let clip = volume(m, scene).unwrap();
                    let mut skip = vec![0; n as usize];
                    layer.reset();
                    layer.prepare(m, &rigid, &spans, Some(&mut skip), None);
                    let packed: Vec<_> = layer.runs.iter().cloned().flatten().collect();
                    let mut expected = Vec::new();
                    let mut leaves = chunks.iter();
                    let mut slot = 0;
                    for (index, rows) in groups.iter().enumerate() {
                        expected.clear();
                        for group in rows.chunks(CASTER_GROUP) {
                            let outside = clip.disjoint(leaves.next().unwrap());
                            for &row in group {
                                assert_eq!(skip[row as usize], usize::from(outside));
                                if !outside {
                                    expected.push(slot);
                                }
                                slot += 1;
                            }
                        }
                        let actual = layer.slots.get(index).cloned().unwrap_or(0..0);
                        assert!(actual
                            .map(|i| if packed.is_empty() {
                                i
                            } else {
                                packed[i as usize]
                            })
                            .eq(expected.iter().copied()));
                    }
                    assert_eq!(layer.culled, skip.iter().sum::<usize>());
                    assert_eq!(layer.clear_only, layer.culled == n as usize);
                }
            }
        }
    }

    // X/Z 旋转 45°，光源 Z 压到 WebGPU 的 [0, 1]。
    #[test]
    fn only_identical_shadow_runs_reuse_their_own_index_buffer() {
        use super::super::Visibility;
        use crate::shadow::ShadowCascades;
        use crate::{GpuContext, RigidPackTimings};
        let Ok(context) = GpuContext::headless() else {
            eprintln!("skip: 没有可用 GPU 适配器");
            return;
        };
        let inside = slab(0.);
        let far = slab(20.);
        let k = CASTER_GROUP as u32;
        let groups = [(0..4 * k).collect::<Vec<_>>()];
        let scene = Bounds {
            min: inside.min,
            max: far.max,
        };
        let mut cascades = ShadowCascades {
            count: 2,
            view_proj: [tilted(); 4],
            splits: [0.; 4],
            depth_scale: [1.; 4],
            forward: [0.; 3],
            view_range: [(0., 1.); 4],
        };
        let a = [inside, far, inside, far];
        let b = [far, inside, far, inside];
        let mut visibility = Visibility::default();
        visibility.prepare(&context, (4 * k) as usize, tilted());
        let draw = |v: &mut Visibility, c: &ShadowCascades, chunks: &[Bounds]| {
            let rigid = RigidCasters {
                scene,
                groups: &groups,
                chunks,
            };
            let mut record = RigidPackTimings::default();
            v.shadows(&context, c, Some(rigid), None, Some(&mut record));
            [record.cascades[0][2], record.cascades[1][2]]
        };
        let full = [u64::from(2 * k) * 4; 2];
        assert_eq!(draw(&mut visibility, &cascades, &a), full);
        assert_eq!(draw(&mut visibility, &cascades, &a), [0; 2]);
        assert_eq!(visibility.sun[0].uploaded_runs, [0..k, 2 * k..3 * k]);
        assert_eq!(draw(&mut visibility, &cascades, &b), full);
        assert_eq!(visibility.sun[0].uploaded_runs, [k..2 * k, 3 * k..4 * k]);
        // 改变一层的投影，使其借用连续索引，另一层仍复用压实数据。
        cascades.view_proj[0][0] = f32::NAN;
        assert_eq!(draw(&mut visibility, &cascades, &b), [0; 2]);
        assert_eq!(visibility.shadow(Some(0)).count, 4 * k);
        assert_eq!(visibility.shadow(Some(1)).count, 2 * k);
        cascades.view_proj[0] = tilted();
        assert_eq!(draw(&mut visibility, &cascades, &b), [0; 2]);
        // 同一设备缓冲改给单模型后，无论全可见或部分可见，都不能复用旧的多模型槽段。
        for boxes in [vec![Some(inside)], vec![Some(inside), Some(far)]] {
            visibility.regroup(boxes.into_iter());
            visibility.shadows(&context, &cascades, None, None, None);
            assert!(visibility.sun[0].uploaded_runs.is_empty());
            visibility.regroup(std::iter::empty());
            assert_eq!(draw(&mut visibility, &cascades, &b), full);
            assert_eq!(visibility.shadow(Some(0)).count, 2 * k);
        }
    }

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
