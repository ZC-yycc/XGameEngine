//! 相机和每个方向光级联独立选择实例。单模型按簇筛选，多模型刚体的方向光
//! 仅在可见区间不连续时写入 4 字节槽号。点光、形变与小批次共用顺序索引。

use super::camera::Mat4;
use super::draw::DrawList;
use super::gpu::GpuContext;
use super::mesh::Mesh;
use super::shadow::{ShadowCascades, SHADOW_CASCADES};
use super::shot::Bounds;
use std::ops::Range;

mod capture;
mod cascade;
pub(crate) mod regroup;
pub(crate) use capture::CameraSource;
pub use capture::{InstanceVisibility, ViewVisibility, VisibilityCapture};
pub(crate) use cascade::{ReceiverView, RigidCasters, CASTER_GROUP};

// 对大批次按连续实例合并包围盒，机位变化时不再逐实例投影。
// 空间相距很远的相邻行提前分组，避免一条横跨整个场景的盒子挡住剔除。
pub(super) const MIN_INSTANCES: usize = 2048;
const GROUP_SIZE: u32 = 32;

#[derive(Clone)]
struct Cluster {
    bounds: Bounds,
    slots: Range<u32>,
}

impl Cluster {
    fn accepts(&self, bounds: &Bounds) -> bool {
        if self.slots.end - self.slots.start >= GROUP_SIZE {
            return false;
        }
        // 紧邻行通常能入组。三轴同时比较，避免每行按轴依次跳转。
        let mut accepts = true;
        for a in 0..3 {
            let span = bounds.max[a] - bounds.min[a];
            let width = self.bounds.max[a] - self.bounds.min[a];
            let padding = if span > width { span } else { width };
            accepts &= (bounds.min[a] <= self.bounds.max[a] + padding)
                & (bounds.max[a] >= self.bounds.min[a] - padding);
        }
        accepts
    }

    fn build(groups: &mut Vec<Self>, boxes: impl Iterator<Item = Option<Bounds>>) {
        groups.clear();
        Self::append(groups, boxes, 0, None);
    }

    fn append(
        groups: &mut Vec<Self>,
        boxes: impl Iterator<Item = Option<Bounds>>,
        start: u32,
        mut current: Option<Self>,
    ) {
        for (index, bounds) in boxes.enumerate() {
            let Some(bounds) = bounds else {
                groups.clear();
                return;
            };
            if let Some(last) = &mut current {
                if last.accepts(&bounds) {
                    include_finite(&mut last.bounds, &bounds);
                    last.slots.end += 1;
                    continue;
                }
            }
            // 组内逐行更新局部值，到边界才写一次结果数组。
            let slot = start + index as u32;
            if let Some(done) = current.replace(Self {
                bounds,
                slots: slot..slot + 1,
            }) {
                groups.push(done);
            }
        }
        if let Some(done) = current {
            groups.push(done);
        }
    }
}

/// 合并已验证有序且有限的盒子，累积值也可以从 EMPTY 开始。
pub(super) fn include_finite(total: &mut Bounds, part: &Bounds) {
    for a in 0..3 {
        // 即使端点相等也保留先到者的位模式，包括正负零。
        let min = total.min[a];
        let max = total.max[a];
        total.min[a] = if part.min[a] < min { part.min[a] } else { min };
        total.max[a] = if part.max[a] > max { part.max[a] } else { max };
    }
}

/// 一组实例共享同一局部包围盒。只在三轴都精确关于原点对称时折叠两端的乘加。
pub(super) struct InstanceBounds {
    local: Bounds,
    symmetric: bool,
}

impl InstanceBounds {
    pub(super) fn new(local: Bounds) -> Self {
        Self {
            symmetric: local.min == local.max.map(|x| -x),
            local,
        }
    }

    pub(super) fn transform(&self, model: Mat4) -> Option<Bounds> {
        if model[3] != 0.0 || model[7] != 0.0 || model[11] != 0.0 || model[15] != 1.0 {
            return None;
        }
        let bounds = if self.symmetric {
            // 正负投影的舍入互为相反数。保持列顺序与末尾平移，零半径也从正零开始。
            let [x, y, z] = self.local.max.map(f32::abs);
            let mut bounds = Bounds::EMPTY;
            for a in 0..3 {
                let radius = model[a].abs() * x + model[4 + a].abs() * y + model[8 + a].abs() * z;
                bounds.min[a] = (0.0 - radius) + model[12 + a];
                bounds.max[a] = radius + model[12 + a];
            }
            bounds
        } else {
            affine_bounds(&self.local, model)
        };
        // 每个剩余系数都参与端点乘加。非有限值与计算溢出统一在结果处拒绝。
        bounds
            .min
            .iter()
            .chain(&bounds.max)
            .all(|x| x.is_finite())
            .then_some(bounds)
    }
}

/// 齐次 w 恒为 1。两端先分别投影再排序，沿用 transform_point 的加法次序。
/// 不用 min/max 忽略 NaN，保留错误值供调用方拒绝。
fn affine_bounds(local: &Bounds, model: Mat4) -> Bounds {
    let mut result = Bounds::EMPTY;
    for axis in 0..3 {
        let mut lo = 0.0;
        let mut hi = 0.0;
        for column in 0..3 {
            let factor = model[column * 4 + axis];
            let a = factor * local.min[column];
            let b = factor * local.max[column];
            let (lower, upper) = if a < b { (a, b) } else { (b, a) };
            lo += lower;
            hi += upper;
        }
        result.min[axis] = lo + model[12 + axis];
        result.max[axis] = hi + model[12 + axis];
    }
    result
}

// WebGPU 齐次裁剪的六个半空间。只有最大支撑点也严格落在平面外才丢整组。
// 在消去大坐标前预留浮点运算误差，非有限输入和贴边盒一律保留。
pub(super) struct Frustum {
    planes: [[f32; 4]; 6],
    scale: [f32; 4],
}

impl Frustum {
    pub(super) fn new(matrix: Mat4) -> Self {
        let row = |i: usize| [matrix[i], matrix[i + 4], matrix[i + 8], matrix[i + 12]];
        let w = row(3);
        let plane = |i: usize, sign: f32| std::array::from_fn(|j| w[j] + sign * row(i)[j]);
        let scale = std::array::from_fn(|j| (0..4).map(|i| row(i)[j].abs()).fold(0.0, f32::max));
        Self {
            scale,
            planes: [
                plane(0, 1.0),
                plane(0, -1.0),
                plane(1, 1.0),
                plane(1, -1.0),
                row(2),
                plane(2, -1.0),
            ],
        }
    }

    fn outside_threshold(&self, bounds: &Bounds) -> f32 {
        // 远平面 w-z 的两项可能相消，不能用相减之后的系数估算舍入误差。
        let mut scale = self.scale[3] + 1.0;
        for a in 0..3 {
            scale += self.scale[a] * bounds.min[a].abs().max(bounds.max[a].abs());
        }
        -32.0 * f32::EPSILON * scale
    }

    fn support<const MAX: bool>(plane: &[f32; 4], bounds: &Bounds) -> f32 {
        let mut distance = plane[3];
        for (axis, &coefficient) in plane[..3].iter().enumerate() {
            let extreme = if (coefficient < 0.0) == MAX {
                bounds.min[axis]
            } else {
                bounds.max[axis]
            };
            distance += extreme * coefficient;
        }
        distance
    }

    pub(super) fn intersects(&self, bounds: &Bounds) -> bool {
        let threshold = self.outside_threshold(bounds);
        !self
            .planes
            .iter()
            .any(|p| Self::support::<true>(p, bounds) < threshold)
    }
}

struct Band {
    start: usize,
    near: f32,
    far: f32,
}

// 透视投影的 w 行给出相机前向。仅交换主轴上完全分离且远近相反的区间。
// 有重叠或深度量化可能打平时合回原序，保住 Less 下同深度的首个实体。
fn front_to_back(visible: &mut [usize], groups: &[Cluster], matrix: Mat4, bands: &mut Vec<Band>) {
    let forward = [matrix[3], matrix[7], matrix[11]];
    let axis = (0..3)
        .max_by(|&a, &b| forward[a].abs().total_cmp(&forward[b].abs()))
        .unwrap();
    if forward[axis].abs() < 0.5 || !matrix.iter().all(|x| x.is_finite()) {
        return;
    }
    let direction = forward[axis].signum();
    let projection_scale = matrix[2 + axis * 4] / forward[axis];
    let z_offset = (matrix[14] - projection_scale * matrix[15]).abs();
    if z_offset <= f32::EPSILON {
        return;
    }
    bands.clear();
    for (i, &index) in visible.iter().enumerate() {
        let bounds = &groups[index].bounds;
        let mut w = matrix[15];
        for (a, &f) in forward.iter().enumerate() {
            w += (f * bounds.min[a]).max(f * bounds.max[a]);
        }
        // 透视深度 a + b/w 的导数绝对值为 |b|/w²，用组内最远点放大深度误差。
        let padding = 4.0
            * f32::EPSILON
            * (w * w / z_offset + bounds.min[axis].abs() + bounds.max[axis].abs() + 1.0);
        let a = direction * bounds.min[axis];
        let b = direction * bounds.max[axis];
        let mut band = Band {
            start: i,
            near: a.min(b) - padding,
            far: a.max(b) + padding,
        };
        while bands.last().is_some_and(|prev| prev.near <= band.far) {
            let prev = bands.pop().unwrap();
            band.start = prev.start;
            band.near = prev.near.min(band.near);
            band.far = prev.far.max(band.far);
        }
        bands.push(band);
    }
    if bands.len() < 2 {
        return;
    }
    let mut end = visible.len();
    for band in bands.iter().rev() {
        visible[band.start..end].reverse();
        end = band.start;
    }
    visible.reverse();
}

#[derive(Default)]
struct Scratch {
    bands: Vec<Band>,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Indices {
    // 组号随实际上传的索引缓存，各机位独立持有。采样命中旧矩阵时也能逐项核对。
    groups: Vec<usize>,
    buffer: Option<wgpu::Buffer>,
    // 只记该缓冲中最后一次压实上传的精确槽段。连续绘制借用 direct，未覆盖这里的内容。
    uploaded_runs: Vec<Range<u32>>,
    matrix: Option<[u32; 16]>,
    // 全体可见且仍按原序绘制时，直接借用视图已有的顺序索引。
    ordered: bool,
    pub count: u32,
}

impl Indices {
    pub fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.as_ref().expect("实例索引已经上传").slice(..)
    }

    fn upload(&mut self, context: &GpuContext, bytes: &[u8]) {
        self.uploaded_runs.clear();
        self.count = (bytes.len() / 4) as u32;
        let size = bytes.len().max(4) as u64;
        if self.buffer.as_ref().is_none_or(|b| b.size() < size) {
            self.buffer = Some(context.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("xgc-visible-instances"),
                size: size.next_power_of_two(),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::VERTEX,
                mapped_at_creation: false,
            }));
        }
        if !bytes.is_empty() {
            context
                .queue()
                .write_buffer(self.buffer.as_ref().unwrap(), 0, bytes);
        }
    }

    fn upload_runs(
        &mut self,
        context: &GpuContext,
        layer: &cascade::Layer,
        scratch: &mut Scratch,
        elapsed: impl Fn() -> u64,
    ) -> (u64, u64, u64, u64) {
        let write = !layer.runs.is_empty() && layer.runs != self.uploaded_runs;
        let selected = elapsed();
        if !write {
            return (0, selected, selected, selected);
        }
        let bytes = &mut scratch.bytes;
        bytes.clear();
        for slots in &layer.runs {
            bytes.extend(slots.clone().flat_map(u32::to_le_bytes));
        }
        let encoded = elapsed();
        self.upload(context, bytes);
        self.uploaded_runs.clone_from(&layer.runs);
        self.matrix = None;
        debug_assert_eq!(layer.slots.last().unwrap().end, self.count);
        (bytes.len() as u64, selected, encoded, elapsed())
    }

    fn update(
        &mut self,
        context: &GpuContext,
        groups: &[Cluster],
        matrix: Mat4,
        sort: bool,
        scratch: &mut Scratch,
    ) {
        let key = matrix.map(f32::to_bits);
        if self.matrix == Some(key) {
            return;
        }
        let frustum = Frustum::new(matrix);
        let finite = matrix.iter().all(|x| x.is_finite());
        let visible = &mut self.groups;
        visible.clear();
        visible.extend(
            (0..groups.len()).filter(|&i| !finite || frustum.intersects(&groups[i].bounds)),
        );
        if sort {
            front_to_back(visible, groups, matrix, &mut scratch.bands)
        }
        self.ordered =
            visible.len() == groups.len() && (!sort || visible.iter().copied().eq(0..groups.len()));
        if self.ordered {
            // 单模型改用顺序索引后 count 已不再表示上一次压实数据。
            self.uploaded_runs.clear();
            // 不能用顺序缓冲的分配容量计数，它有额外的幂次余量。
            self.count = groups.last().map_or(0, |group| group.slots.end);
            self.matrix = Some(key);
            return;
        }
        scratch.bytes.clear();
        for &index in visible.iter() {
            scratch
                .bytes
                .extend(groups[index].slots.clone().flat_map(u32::to_le_bytes));
        }
        self.upload(context, &scratch.bytes);
        self.matrix = Some(key);
    }
}

#[derive(Default)]
pub(super) struct Visibility {
    capture: Option<VisibilityCapture>,
    local: Option<Bounds>,
    groups: Vec<Cluster>,
    blocks: Vec<regroup::Block>,
    direct: Indices,
    main: Indices,
    sun: [Indices; SHADOW_CASCADES],
    rigid_sun: [cascade::Layer; SHADOW_CASCADES],
    rigid_main: cascade::Layer,
    camera_skips: Vec<usize>,
    camera_groups: Vec<usize>,
    caster_spans: Vec<Bounds>,
    captured_skips: Vec<usize>,
    scratch: Scratch,
}

impl Visibility {
    pub fn rebuild(&mut self, list: &DrawList, mesh: Option<&Mesh>) {
        self.local = mesh
            .filter(|mesh| {
                mesh.morph.is_none() && mesh.positions.iter().flatten().all(|v| v.is_finite())
            })
            .and_then(Bounds::from_mesh);
        let bounds = self.local.map(InstanceBounds::new);
        self.regroup(
            list.items
                .iter()
                .map(|item| bounds.as_ref()?.transform(item.transform)),
        );
    }

    pub fn local_bounds(&self) -> Option<Bounds> {
        self.local
    }

    /// 变换更新可以并行算每行的盒子，合组仍按持久 ID 顺序，边界与完整重建相同。
    pub fn regroup(&mut self, boxes: impl Iterator<Item = Option<Bounds>>) {
        Cluster::build(&mut self.groups, boxes);
        self.invalidate_indices();
    }

    fn invalidate_indices(&mut self) {
        self.main.matrix = None;
        for layer in &mut self.sun {
            layer.matrix = None
        }
    }

    /// 方向光拟合必须包含视锥外的投影物。分组覆盖完整绘制列表，否则整批回退。
    pub fn scene_bounds(&self) -> Option<Bounds> {
        let (first, rest) = self.groups.split_first()?;
        let mut bounds = first.bounds;
        for group in rest {
            bounds.union_point(group.bounds.min);
            bounds.union_point(group.bounds.max);
        }
        Some(bounds)
    }

    pub fn prepare(&mut self, context: &GpuContext, count: usize, matrix: Mat4) {
        self.rigid_main.reset();
        self.camera_skips.clear();
        self.camera_groups.clear();
        if self.direct.count < count as u32 {
            self.scratch.bytes.clear();
            self.scratch
                .bytes
                .extend((0..(count as u32).next_power_of_two()).flat_map(u32::to_le_bytes));
            self.direct.upload(context, &self.scratch.bytes);
        }
        if !self.groups.is_empty() {
            self.main
                .update(context, &self.groups, matrix, true, &mut self.scratch);
        }
    }

    pub fn clear_only(&self, level: usize) -> bool {
        self.rigid_sun[level].clear_only
    }

    pub fn caster_slots(&self, level: usize) -> &[Range<u32>] {
        &self.rigid_sun[level].slots
    }

    pub fn shadows(
        &mut self,
        context: &GpuContext,
        cascades: &ShadowCascades,
        rigid: Option<RigidCasters<'_>>,
        receivers: Option<ReceiverView>,
        mut timings: Option<&mut crate::RigidPackTimings>,
    ) {
        // 每帧重新使用实际投影矩阵测试，不能沿用上一个机位的空层。
        self.rigid_sun.iter_mut().for_each(cascade::Layer::reset);
        self.captured_skips.clear();
        if self.groups.is_empty() {
            if let Some(rigid) = rigid {
                let start = timings.is_some().then(std::time::Instant::now);
                let elapsed = || start.map_or(0, |t| t.elapsed().as_nanos() as u64);
                if let Some(record) = timings.as_deref_mut() {
                    record.cascades.clear();
                    record.cascades.reserve(cascades.count);
                }
                cascade::collect_spans(&rigid, &mut self.caster_spans);
                if self.capture.is_some() {
                    self.captured_skips
                        .resize(rigid.groups.iter().map(Vec::len).sum(), 0);
                }
                for (level, ((layer, indices), &matrix)) in self
                    .rigid_sun
                    .iter_mut()
                    .zip(&mut self.sun)
                    .zip(&cascades.view_proj[..cascades.count])
                    .enumerate()
                {
                    let capture = self
                        .capture
                        .is_some()
                        .then_some(self.captured_skips.as_mut_slice());
                    let begin = elapsed();
                    let view = if level == SHADOW_CASCADES - 1 {
                        receivers
                    } else {
                        None
                    };
                    layer.prepare(matrix, &rigid, &self.caster_spans, capture, view);
                    // 光矩阵与投射体每帧重算。相同总数也可能有不同空洞，须核对全部起止槽。
                    let (written, selected, encoded, uploaded) =
                        indices.upload_runs(context, layer, &mut self.scratch, elapsed);
                    if let Some(record) = timings.as_deref_mut() {
                        record.cascades.push([
                            layer.culled as u64,
                            layer.runs.len() as u64,
                            written,
                            begin,
                            selected,
                            encoded,
                            uploaded,
                        ]);
                    }
                }
            }
            return;
        }
        for (slots, matrix) in self
            .sun
            .iter_mut()
            .zip(cascades.view_proj)
            .take(cascades.count)
        {
            slots.update(context, &self.groups, matrix, false, &mut self.scratch);
        }
    }

    /// 方向光完成完整投射体筛选后，借用同一帧的包围盒。按主视角实际投影重新分类。
    pub(crate) fn mixed_camera(
        &mut self,
        context: &GpuContext,
        matrix: Mat4,
        rigid: &RigidCasters<'_>,
    ) {
        debug_assert!(self.groups.is_empty());
        let capture = self.capture.as_ref().map(|_| {
            let len = rigid.groups.iter().map(Vec::len).sum();
            self.camera_groups.resize(len, 0);
            self.camera_skips.resize(len, 0);
            for (id, rows) in rigid
                .groups
                .iter()
                .flat_map(|g| g.chunks(CASTER_GROUP))
                .enumerate()
            {
                for &row in rows {
                    self.camera_groups[row as usize] = id;
                }
            }
            self.camera_skips.as_mut_slice()
        });
        self.rigid_main
            .camera(matrix, rigid, &self.caster_spans, capture);
        self.main
            .upload_runs(context, &self.rigid_main, &mut self.scratch, || 0);
    }

    pub fn camera_slots(&self) -> &[Range<u32>] {
        &self.rigid_main.slots
    }

    pub fn main(&self) -> &Indices {
        if self.groups.is_empty() {
            return if self.rigid_main.runs.is_empty() {
                &self.direct
            } else {
                &self.main
            };
        }
        if self.main.ordered {
            &self.direct
        } else {
            &self.main
        }
    }

    pub fn shadow(&self, level: Option<usize>) -> &Indices {
        // 每个有效级联保留真实的投射体绘制。整级判空时保守提交完整列表，
        // 不用空 draw 冒充投射体，也不把相机列表借给阴影。
        if let Some(i) = level.filter(|&i| {
            if self.groups.is_empty() {
                !self.rigid_sun[i].runs.is_empty()
            } else {
                self.sun[i].count > 0 && !self.sun[i].ordered
            }
        }) {
            &self.sun[i]
        } else {
            &self.direct
        }
    }

    pub fn culled(&self, count: usize, levels: usize) -> (usize, usize) {
        if self.groups.is_empty() {
            return (
                self.rigid_main.culled,
                self.rigid_sun.iter().take(levels).map(|l| l.culled).sum(),
            );
        }
        (
            count - self.main.count as usize,
            self.sun
                .iter()
                .take(levels)
                .filter(|v| v.count > 0)
                .map(|v| count - v.count as usize)
                .sum(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{look_at_rh, mul, orthographic_rh, perspective_rh_zo, transform_point};

    #[test]
    fn cluster_padding_is_inclusive_and_equal_endpoints_keep_signed_zero() {
        let base = Bounds {
            min: [-1.0; 3],
            max: [1.0; 3],
        };
        let group = Cluster {
            bounds: base,
            slots: 0..31,
        };
        for axis in 0..3 {
            for sign in [-1.0, 1.0] {
                let mut next = base;
                next.min[axis] = sign * 3.0;
                next.max[axis] = sign * 3.0;
                assert!(group.accepts(&next));
                next.min[axis] = sign * 3.0_f32.next_up();
                next.max[axis] = next.min[axis];
                assert!(!group.accepts(&next));
                // 后来的盒子跨度更大时，允许按它自己的宽度并组。
                if sign > 0.0 {
                    next.max[axis] = 8.0;
                } else {
                    next.min[axis] = -8.0;
                }
                assert!(group.accepts(&next));
            }
        }
        let mut total = Bounds::EMPTY;
        for zero in [-0.0, 0.0] {
            include_finite(
                &mut total,
                &Bounds {
                    min: [zero; 3],
                    max: [-zero; 3],
                },
            );
        }
        assert_eq!(total.min.map(f32::to_bits), [(-0.0_f32).to_bits(); 3]);
        assert_eq!(total.max.map(f32::to_bits), [0; 3]);
        let full = Cluster {
            bounds: base,
            slots: 0..32,
        };
        assert!(!full.accepts(&base));
    }

    #[test]
    fn cluster_ranges_preserve_extrema_gaps_and_invalid_rows() {
        let mut boxes = Vec::new();
        for i in 0..70 {
            let x = i as f32 + if i < 35 { 0.0 } else { 1024.0 };
            let y = (i as f32).sin();
            boxes.push(Some(Bounds {
                min: [x, y, -x],
                max: [x + 1., y + 1., -x + 1.],
            }));
        }
        let mut groups = Vec::new();
        Cluster::build(&mut groups, boxes.iter().copied());
        assert_eq!(groups.len(), 4);
        for (group, range) in groups.iter().zip([0..32, 32..35, 35..67, 67..70]) {
            assert_eq!(group.slots, range);
            let mut reference = Bounds::EMPTY;
            for index in range {
                let b = boxes[index as usize].unwrap();
                reference.union_point(b.min);
                reference.union_point(b.max);
            }
            assert_eq!(group.bounds, reference);
        }
        boxes[68] = None;
        Cluster::build(&mut groups, boxes.into_iter());
        assert!(groups.is_empty());
    }

    #[test]
    fn affine_extrema_match_all_eight_corners() {
        let local = Bounds {
            min: [-2.5, -1.0, 1.25],
            max: [0.75, 8.0, 4.0],
        };
        for i in -256..256 {
            let f = i as f32 / 31.0;
            let model = crate::camera::model_matrix(&xgc_world::GlobalTransform {
                position: [f, -f * 3000.0, -1e-5],
                rotation: [0.0, f.sin(), 0.0, f.cos()],
                scale: [f, -0.75, 2.5],
            });
            assert_eq!(affine_bounds(&local, model), local.transformed(model));
        }
    }

    #[test]
    fn shared_extents_preserve_endpoint_bits_and_guard_asymmetry() {
        let mut state = 11u32;
        let mut sample = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state as i32) as f32 / 16777216.
        };
        let tiny = f32::from_bits(1);
        for max in [[0.5; 3], [7.25, 0., -0.], [tiny, 0.03125, 65535.5]] {
            let mut local = Bounds {
                min: max.map(|x| -x),
                max,
            };
            let project = InstanceBounds::new(local);
            assert!(project.symmetric);
            for i in 0..2048 {
                let mut m = std::array::from_fn(|_| sample());
                for a in [3, 7, 11] {
                    m[a] = 0.;
                }
                m[15] = 1.;
                if i == 0 {
                    m[..15].fill(-0.);
                }
                let b = project.transform(m).unwrap();
                let expected = affine_bounds(&local, m);
                assert_eq!(b.min.map(f32::to_bits), expected.min.map(f32::to_bits));
                assert_eq!(b.max.map(f32::to_bits), expected.max.map(f32::to_bits));
                assert_eq!(b, local.transformed(m));
            }
            for (a, extent) in max.into_iter().enumerate() {
                local.min[a] = (-extent).next_down();
                let offset = InstanceBounds::new(local);
                assert!(!offset.symmetric);
                let identity = crate::camera::model_matrix(&Default::default());
                assert_eq!(offset.transform(identity), Some(local));
                local.min[a] = -extent;
            }
        }
    }

    #[test]
    fn asymmetric_projection_matches_corners_under_shear() {
        let mut state = 23u32;
        let mut sample = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state as i32) as f32 / 16777216.
        };
        for i in 0..4096 {
            let min: [f32; 3] = std::array::from_fn(|_| sample());
            let mut local = Bounds {
                min,
                max: min.map(|lo| lo + sample().abs()),
            };
            if i % 2 == 0 {
                local.max[i % 3] = min[i % 3];
            }
            let mut m = std::array::from_fn(|_| sample());
            for a in [3, 7, 11] {
                m[a] = 0.;
            }
            m[15] = 1.;
            let project = InstanceBounds::new(local);
            assert!(!project.symmetric);
            assert_eq!(project.transform(m), Some(local.transformed(m)));
        }
    }

    #[test]
    fn affine_endpoints_reject_invalid_coefficients_and_overflow() {
        let local = Bounds {
            min: [-2., 0., -0.],
            max: [5., 7., 0.],
        };
        let shear = [
            3., -2., 1., 0., -1., -0.5, 0.25, 0., 0., -1., -0., 0., 7., -9., 11., 1.,
        ];
        for local in [
            local,
            Bounds {
                min: [-5., -7., -0.],
                max: local.max,
            },
        ] {
            let project = InstanceBounds::new(local);
            assert_eq!(project.transform(shear), Some(local.transformed(shear)));
            for index in 0..16 {
                for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                    let mut bad = shear;
                    bad[index] = value;
                    assert_eq!(project.transform(bad), None);
                }
            }
            let mut large = shear;
            large[4] = f32::MAX;
            assert_eq!(project.transform(large), None);
        }
    }

    #[test]
    fn whole_scene_bounds_include_distant_clusters_and_reject_invalid_transforms() {
        use xgc_world::{GlobalTransform, MeshRenderer, World};
        let mut world = World::new();
        for n in 0..65 {
            world.spawn((
                GlobalTransform {
                    position: [if n == 64 { -300.0 } else { n as f32 }, 1.0, 2.0],
                    rotation: [0.0, 0.6, 0.0, 0.8],
                    scale: [-1.0, 1.5, 2.5],
                },
                MeshRenderer {
                    model: "builtin://cube".to_owned(),
                },
            ));
        }
        let mut list = crate::build_draw_list(&world);
        let mut meshes = crate::MeshCache::new(".");
        let expected = crate::scene_bounds(&world, &mut meshes).unwrap().unwrap();
        let mesh = meshes.get(&list.items[0].model).unwrap().unwrap();
        let mut visibility = Visibility::default();
        visibility.rebuild(&list, Some(mesh));
        assert!(visibility.groups.len() >= 3);
        assert_eq!(visibility.scene_bounds(), Some(expected));
        list.items[1].transform[0] = f32::NAN;
        visibility.rebuild(&list, Some(mesh));
        assert_eq!(visibility.scene_bounds(), None);
    }

    #[test]
    fn culling_requires_all_eight_corners_outside_one_clip_plane() {
        let view = look_at_rh([2.0, 3.0, 5.0], [0.0; 3], [0.0, 1.0, 0.0]);
        for projection in [
            perspective_rh_zo(1.1, 1.7, 0.1, 30.0),
            orthographic_rh(-4.0, 4.0, -3.0, 3.0, 0.2, 20.0),
        ] {
            let matrix = mul(projection, view);
            let frustum = Frustum::new(matrix);
            let mut culled = 0;
            for i in 0..4096 {
                let min = [i % 16, i / 16 % 16, i / 256].map(|d| d as f32 - 8.5);
                let bounds = Bounds {
                    min,
                    max: min.map(|a| a + 1.0),
                };
                if frustum.intersects(&bounds) {
                    continue;
                }
                culled += 1;
                let distances = bounds.corners().map(|[x, y, z]| {
                    let [x, y, z, w] = transform_point(matrix, [x, y, z, 1.0]);
                    [w + x, w - x, w + y, w - y, z, w - z]
                });
                assert!((0..6).any(|p| distances.iter().all(|d| d[p] < 0.0)));
            }
            assert!((1..4096).contains(&culled));
        }
        let frustum = Frustum::new(perspective_rh_zo(1.1, 1.0, 0.1, 10000.0));
        for z in [-0.1, -10000.0] {
            let p = [0.0, 0.0, z];
            assert!(frustum.intersects(&Bounds { min: p, max: p }));
        }
    }

    #[test]
    fn complete_visibility_reuses_sequential_slots_but_partial_and_sorted_do_not() {
        let Ok(gpu) = GpuContext::headless() else {
            return;
        };
        let mut visibility = Visibility::default();
        let boxes = [-8., -3.].map(|z| {
            Some(Bounds {
                min: [-0.2, -0.2, z - 0.2],
                max: [0.2, 0.2, z + 0.2],
            })
        });
        // 改变批次大小时顺序缓冲有幂次余量，不能把分配大小算成可见数量。
        let full = orthographic_rh(-2., 2., -2., 2., 0.1, 10.);
        visibility.prepare(&gpu, 7, full);
        visibility.regroup(boxes.into_iter());
        visibility.prepare(&gpu, 2, full);
        assert!(std::ptr::eq(visibility.main(), &visibility.direct));
        assert!(visibility.main.buffer.is_none());
        assert_eq!(visibility.culled(2, 0), (0, 0));
        let front = orthographic_rh(-2., 2., -2., 2., 0.1, 5.);
        visibility.prepare(&gpu, 2, front);
        assert!(!std::ptr::eq(visibility.main(), &visibility.direct));
        assert_eq!(visibility.main.groups, [1]);
        assert_eq!(visibility.culled(2, 0), (1, 0));
        let perspective = perspective_rh_zo(1., 1., 0.1, 10.);
        visibility.prepare(&gpu, 2, perspective);
        assert!(!std::ptr::eq(visibility.main(), &visibility.direct));
        assert_eq!(visibility.main.groups, [1, 0]);
        visibility.prepare(&gpu, 2, full);
        assert!(std::ptr::eq(visibility.main(), &visibility.direct));
        // 级联独立选择，不能借相机当前的顺序掩盖部分投影。
        let shadows = ShadowCascades {
            count: 2,
            view_proj: [front, full, full, full],
            splits: [0.; 4],
            depth_scale: [1.; 4],
            forward: [0., 0., -1.],
            view_range: [(0., 1.); 4],
        };
        visibility.shadows(&gpu, &shadows, None, None, None);
        assert!(!std::ptr::eq(
            visibility.shadow(Some(0)),
            &visibility.direct
        ));
        assert!(std::ptr::eq(visibility.shadow(Some(1)), &visibility.direct));
        assert_eq!(visibility.culled(2, 2), (0, 1));
    }

    #[test]
    fn only_separated_bands_change_order() {
        let groups = [
            (80.0, 81.0),
            (79.9999, 79.9999),
            (7.0, 9.0),
            (6.0, 7.0),
            (2.0, 3.0),
        ]
        .map(|(near, far)| Cluster {
            bounds: Bounds {
                min: [-1.0, -1.0, -far],
                max: [1.0, 1.0, -near],
            },
            slots: 0..1,
        });
        let mut visible = [0, 1, 2, 3, 4];
        front_to_back(
            &mut visible,
            &groups,
            orthographic_rh(-2.0, 2.0, -2.0, 2.0, 0.1, 100.0),
            &mut Vec::new(),
        );
        assert_eq!(visible, [0, 1, 2, 3, 4]);
        front_to_back(
            &mut visible,
            &groups,
            perspective_rh_zo(1.0, 1.0, 0.1, 100.0),
            &mut Vec::new(),
        );
        assert_eq!(visible, [4, 2, 3, 0, 1]);
    }
}
