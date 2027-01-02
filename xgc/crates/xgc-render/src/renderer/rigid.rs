//! 刚体只改变换时，复用已按持久 ID 排序的绘制项、分组和合成后的材质。

use super::{MeshRenderer, StaticDrawCache, World};
use crate::camera::model_matrix;
use crate::instanced::stream::{pack_instance, BASIS_BYTES, INSTANCE_BYTES, POSITION_BYTES};
use crate::shot::Bounds;
use crate::visibility::regroup::Block;
use crate::visibility::{include_finite, InstanceBounds, Visibility};
use crate::workers::{RenderWorkers, CHUNK};
use rayon::prelude::*;
use std::sync::Arc;
use xgc_world::GlobalTransform;

// 只缓存与位置无关的投影区间。平移始终最后相加，避免从上帧世界盒减去大坐标丢精度。
#[derive(Clone, Copy, Default)]
pub(super) struct Shape {
    rotation: [u32; 4],
    scale: [u32; 3],
    origin: Option<Bounds>,
}

impl Shape {
    // 串行与并行循环共用同一行更新。让编译器在写入点直接使用当前矩阵和盒子。
    #[inline(always)]
    fn write_instance(
        &mut self,
        tr: &GlobalTransform,
        item: &mut crate::draw::DrawItem,
        streams: (&mut [u8], &mut [u8]),
        project: &InstanceBounds,
        first: bool,
        changed_basis: &mut bool,
    ) -> Option<Bounds> {
        let (position, record) = streams;
        let rotation = tr.rotation.map(f32::to_bits);
        let scale = tr.scale.map(f32::to_bits);
        if first || self.rotation != rotation || self.scale != scale {
            item.transform = model_matrix(tr);
            let mut basis = item.transform;
            basis[12..15].fill(0.0);
            *self = Shape {
                rotation,
                scale,
                origin: project.transform(basis),
            };
            pack_instance(position, record, item);
            *changed_basis = true;
        } else {
            item.transform[12..15].copy_from_slice(&tr.position);
            for (word, x) in position.chunks_exact_mut(4).zip(tr.position) {
                word.copy_from_slice(&x.to_le_bytes());
            }
        }
        self.translated(tr.position)
    }

    fn translated(&self, position: [f32; 3]) -> Option<Bounds> {
        let mut b = self.origin?;
        for (i, offset) in position.into_iter().enumerate() {
            b.min[i] += offset;
            b.max[i] += offset;
            if !b.min[i].is_finite() || !b.max[i].is_finite() {
                return None;
            }
        }
        Some(b)
    }
}

// 缓冲长度只反映已初始化的空间。混合模型可能跳过阴影阶段，不能用长度判断本帧是否可读。
#[derive(PartialEq, Eq)]
pub(super) enum InstanceState {
    Pending,
    Full,
    PositionsOnly,
}

// 按上一帧的空间分组切点同步切开所有可写列，子任务只拿到互不重叠的借用。
struct MovingRows<'a> {
    items: &'a mut [crate::draw::DrawItem],
    shapes: &'a mut [Shape],
    positions: &'a mut [u8],
    bases: &'a mut [u8],
}

impl MovingRows<'_> {
    fn fill(
        self,
        blocks: &mut [Block],
        update: &(impl Fn(Self, &mut Block) -> bool + Sync),
    ) -> bool {
        if let [block] = blocks {
            return update(self, block);
        }
        let (left, right) = blocks.split_at_mut(blocks.len() / 2);
        let n = right[0].rows.start - left[0].rows.start;
        let (ai, bi) = self.items.split_at_mut(n);
        let (a_shapes, b_shapes) = self.shapes.split_at_mut(n);
        let (ap, bp) = self.positions.split_at_mut(n * POSITION_BYTES);
        let (ab, bb) = self.bases.split_at_mut(n * BASIS_BYTES);
        let a = Self {
            items: ai,
            shapes: a_shapes,
            positions: ap,
            bases: ab,
        };
        let b = Self {
            items: bi,
            shapes: b_shapes,
            positions: bp,
            bases: bb,
        };
        let (a, b) = rayon::join(|| a.fill(left, update), || b.fill(right, update));
        a | b
    }
}

impl StaticDrawCache {
    pub(super) fn current_instances(&self) -> Option<&[u8]> {
        (self.instance_state != InstanceState::Pending).then_some(self.instances.as_slice())
    }

    pub(super) fn refresh_transforms(
        &mut self,
        world: &World,
        meshes: &mut crate::MeshCache,
        workers: &RenderWorkers,
        visibility: &mut Visibility,
        markers: &mut super::CpuMarkers,
    ) -> bool {
        let local = visibility.local_bounds();
        if local.is_none() && self.models.rigid.is_none() {
            return false;
        }
        if !world
            .non_transform_versions::<MeshRenderer>()
            .eq(self.non_transform.iter().copied())
        {
            return false;
        }
        // 已交给其他视图的快照不能原地改写。
        let Some(list) = Arc::get_mut(&mut self.list) else {
            return false;
        };
        // 变换版本变化时上层没有走命中分支，仍须固定所有使用中的模型。
        if !self.models.paths.iter().all(|model| meshes.touch(model)) {
            return false;
        }
        // 行序只在非变换版本变化时失效。首次移动再建映射，静态世界不常驻这张表。
        // 以后每帧只重新借用各原型的变换列，避免逐实体扫模型、构造指针表。
        let mut transforms = Vec::with_capacity(self.non_transform.len());
        let first = self.rows.is_empty();
        let mut mapping = Vec::new();
        if first {
            mapping.reserve(list.len());
        }
        world.for_each2_slice::<MeshRenderer, GlobalTransform>(|keys, meshes, column| {
            let group = transforms.len() as u32;
            transforms.push(column);
            if first {
                for (row, (&key, mesh)) in keys.iter().zip(meshes).enumerate() {
                    if !mesh.model.is_empty() {
                        let id = world.entity(key).expect("原型行对应存活实体");
                        mapping.push((id, (group, row as u32)));
                    }
                }
            }
        });
        if first {
            mapping.sort_unstable_by_key(|&(id, _)| id);
            debug_assert!(mapping
                .iter()
                .map(|&(id, _)| id)
                .eq(list.items.iter().map(|item| item.entity)));
            self.rows.extend(mapping.into_iter().map(|(_, row)| row));
        }
        debug_assert_eq!(self.rows.len(), list.len());
        self.bounds = None;
        self.caster_chunks.clear();
        self.versions.clear();
        self.versions
            .extend(world.archetype_versions::<MeshRenderer>());
        let Some(local) = local else {
            // 保留整段空间供后续覆盖，避免按帧清零。没有方向光时由主通道自行打包。
            self.instance_state = InstanceState::Pending;
            // 混合模型没有统一局部盒，各组按自己的槽序打包。这里只有矩阵需要更新。
            let update = |items: &mut [crate::draw::DrawItem], rows: &[(u32, u32)]| {
                for (item, &(group, row)) in items.iter_mut().zip(rows) {
                    item.transform = model_matrix(&transforms[group as usize][row as usize]);
                }
            };
            if let Some(pool) = workers.pool_for(list.len()) {
                pool.install(|| {
                    list.items
                        .par_chunks_mut(CHUNK)
                        .zip(self.rows.par_chunks(CHUNK))
                        .for_each(|(items, rows)| {
                            workers.mark();
                            update(items, rows);
                        });
                });
            } else {
                update(&mut list.items, &self.rows);
            }
            return true;
        };
        let project = InstanceBounds::new(local);
        self.shapes.resize(list.len(), Shape::default());
        self.instances.resize(list.len() * INSTANCE_BYTES, 0);
        let (positions, bases) = self.instances.split_at_mut(list.len() * POSITION_BYTES);
        // 每块拿到不重叠的输出区间。矩阵仍写回绘制项供阴影和可见性诊断读取。
        let pool = workers.pool_for(list.len());
        let blocks = visibility.moving_blocks(list.len(), pool.is_some());
        let rows = MovingRows {
            items: &mut list.items,
            shapes: &mut self.shapes,
            positions,
            bases,
        };
        let update = |chunk: MovingRows<'_>, block: &mut Block| {
            if pool.is_some() {
                workers.mark();
            }
            let mut changed_basis = false;
            if pool.is_some() {
                let records = chunk
                    .items
                    .iter_mut()
                    .zip(&self.rows[block.rows.clone()])
                    .zip(chunk.shapes)
                    .zip(chunk.positions.chunks_exact_mut(POSITION_BYTES))
                    .zip(chunk.bases.chunks_exact_mut(BASIS_BYTES));
                block.build_parallel(records.map(
                    |((((item, &(group, row)), shape), position), record)| {
                        shape.write_instance(
                            &transforms[group as usize][row as usize],
                            item,
                            (position, record),
                            &project,
                            first,
                            &mut changed_basis,
                        )
                    },
                ));
            } else {
                let rows = block.rows.clone();
                block.build_serial(|boxes| {
                    for (((((item, &(group, row)), bounds), shape), position), record) in chunk
                        .items
                        .iter_mut()
                        .zip(&self.rows[rows])
                        .zip(boxes)
                        .zip(chunk.shapes)
                        .zip(chunk.positions.chunks_exact_mut(POSITION_BYTES))
                        .zip(chunk.bases.chunks_exact_mut(BASIS_BYTES))
                    {
                        *bounds = shape.write_instance(
                            &transforms[group as usize][row as usize],
                            item,
                            (position, record),
                            &project,
                            first,
                            &mut changed_basis,
                        );
                    }
                });
            }
            changed_basis
        };
        markers.mark("mapping");
        let changed_basis = if let Some(pool) = pool {
            pool.install(|| rows.fill(blocks, &update))
        } else {
            update(rows, &mut blocks[0])
        };
        self.instance_state = if changed_basis {
            InstanceState::Full
        } else {
            InstanceState::PositionsOnly
        };
        markers.mark("rigid");
        visibility.merge_moving(|i| {
            let (group, row) = self.rows[i];
            self.shapes[i].translated(transforms[group as usize][row as usize].position)
        });
        markers.mark("clusters");
        true
    }
}

impl crate::frame_color::FrameModels {
    /// 拟合方向光时只读一次刚体，同时生成主通道分组实例流和投射体矩阵。
    /// 每组内部按平移段、基向量与材质段连续存放。任务之间不共享写区间。
    pub(crate) fn pack_and_bound(
        &self,
        meshes: &crate::MeshCache,
        list: &crate::draw::DrawList,
        (stream, casters): (&mut Vec<u8>, &mut Vec<u8>),
        caster_chunks: &mut Vec<Bounds>,
        workers: &RenderWorkers,
        mut timing: Option<&mut super::RigidPackTimings>,
    ) -> Option<Bounds> {
        caster_chunks.clear();
        let groups = self.rigid.as_ref()?;
        let Some(local) = self
            .paths
            .iter()
            .map(|path| meshes.resident_bounds(path))
            .collect::<Option<Vec<_>>>()
        else {
            stream.clear();
            casters.clear();
            return None;
        };
        let start = timing.is_some().then(std::time::Instant::now);
        let elapsed = || start.map_or(0, |t| t.elapsed().as_nanos() as u64);
        let previous = stream.len();
        stream.resize(list.len() * INSTANCE_BYTES, 0);
        if let Some(record) = timing.as_deref_mut() {
            record.resized_ns = elapsed();
            record.previous_bytes = previous;
            record.requested_bytes = stream.len();
            let tasks = groups.iter().map(|rows| rows.len().div_ceil(CHUNK)).sum();
            record.tasks.resize(tasks, [0; 5]);
            if record.clock.is_some() {
                record.clocks.resize(tasks, [[0; 3]; 2]);
            }
        }
        let clock = timing.as_ref().and_then(|r| r.clock);
        let mut slots = timing
            .as_deref_mut()
            .map(|r| (r.tasks.iter_mut(), r.clocks.iter_mut()));
        casters.resize(list.len() * 64, 0);
        let mut matrices = casters.as_mut_slice();
        let mut dst = stream.as_mut_slice();
        // 调度仍以 1,024 项为单位。任务内顺手记录较小的连续范围，模型尾段单独计算。
        let step = if list.len() >= crate::visibility::MIN_INSTANCES {
            crate::visibility::CASTER_GROUP
        } else {
            CHUNK
        };
        let count = groups.iter().map(|rows| rows.len().div_ceil(step)).sum();
        caster_chunks.resize(count, Bounds::EMPTY);
        let mut parts = caster_chunks.as_mut_slice();
        let mut chunks = Vec::with_capacity(groups.len() + list.len() / CHUNK);
        for (rows, bounds) in groups.iter().zip(local) {
            let (group, rest) = dst.split_at_mut(rows.len() * INSTANCE_BYTES);
            dst = rest;
            let (shadow, rest) = matrices.split_at_mut(rows.len() * 64);
            matrices = rest;
            let (positions, bases) = group.split_at_mut(rows.len() * POSITION_BYTES);
            for (((rows, positions), bases), depth) in rows
                .chunks(CHUNK)
                .zip(positions.chunks_mut(CHUNK * POSITION_BYTES))
                .zip(bases.chunks_mut(CHUNK * BASIS_BYTES))
                .zip(shadow.chunks_mut(CHUNK * 64))
            {
                let (output, rest) = parts.split_at_mut(rows.len().div_ceil(step));
                parts = rest;
                let task = slots
                    .as_mut()
                    .map(|(jobs, clocks)| (jobs.next().unwrap(), clocks.next()));
                chunks.push((rows, positions, bases, depth, bounds, output, task));
            }
        }
        debug_assert!(dst.is_empty() && matrices.is_empty() && parts.is_empty());
        type Chunk<'a> = (
            &'a [u32],
            &'a mut [u8],
            &'a mut [u8],
            &'a mut [u8],
            Bounds,
            &'a mut [Bounds],
            Option<(&'a mut [u64; 5], Option<&'a mut [[u64; 3]; 2]>)>,
        );
        let fill = |(rows, positions, bases, depth, local, output, task): Chunk<'_>| {
            let begin = elapsed();
            let before = clock.map(|read| read());
            let project = InstanceBounds::new(local);
            let mut items = rows
                .iter()
                .zip(positions.chunks_exact_mut(POSITION_BYTES))
                .zip(bases.chunks_exact_mut(BASIS_BYTES))
                .zip(depth.chunks_exact_mut(64));
            // 分组在任务内连续，累积完才写回。模型尾组可以短于 step。
            for part in output.iter_mut() {
                let mut bounds = Bounds::EMPTY;
                for (((&row, position), record), matrix) in items.by_ref().take(step) {
                    let item = &list.items[row as usize];
                    include_finite(&mut bounds, &project.transform(item.transform)?);
                    pack_instance(position, record, item);
                    crate::shadow::write_caster(matrix, item);
                }
                *part = bounds;
            }
            debug_assert_eq!(items.len(), 0);
            let written = elapsed();
            let mut bounds = Bounds::EMPTY;
            for part in output {
                include_finite(&mut bounds, part);
            }
            if let Some((task, counter)) = task {
                if let (Some(out), Some(first), Some(read)) = (counter, before, clock) {
                    *out = [first, read()];
                }
                let finish = elapsed();
                *task = [
                    rayon::current_thread_index().unwrap_or(0) as u64,
                    rows.len() as u64,
                    begin,
                    written,
                    finish,
                ];
            }
            Some(bounds)
        };
        let merge = |a: Option<Bounds>, b: Option<Bounds>| {
            let mut scene = a?;
            let bounds = b?;
            include_finite(&mut scene, &bounds);
            Some(scene)
        };
        let dispatch = elapsed();
        let total = if let Some(pool) = workers.pool_for(list.len()) {
            pool.install(|| {
                chunks
                    .into_par_iter()
                    .map(|chunk| {
                        workers.mark();
                        fill(chunk)
                    })
                    .reduce_with(merge)
            })
        } else {
            chunks.into_iter().map(fill).reduce(merge)
        }
        .flatten();
        if let Some(record) = timing {
            record.dispatch_ns = dispatch;
            record.joined_ns = elapsed();
            if total.is_none() {
                record.tasks.clear();
                record.clocks.clear();
            }
        }
        if total.is_none() {
            // 任一矩阵不适用仿射拟合时，两个通道都不能使用写了一部分的缓冲。
            stream.clear();
            casters.clear();
            caster_chunks.clear();
        }
        total
    }
}
