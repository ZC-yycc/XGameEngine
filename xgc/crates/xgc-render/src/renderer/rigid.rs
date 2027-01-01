//! 刚体只改变换时，复用已按持久 ID 排序的绘制项、分组和合成后的材质。

use super::{MeshRenderer, StaticDrawCache, World};
use crate::camera::model_matrix;
use crate::instanced::stream::{pack_instance, BASIS_BYTES, INSTANCE_BYTES, POSITION_BYTES};
use crate::shot::Bounds;
use crate::visibility::{instance_bounds, Visibility};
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

impl StaticDrawCache {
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
        self.versions.clear();
        self.versions
            .extend(world.archetype_versions::<MeshRenderer>());
        let Some(local) = local else {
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
        self.shapes.resize(list.len(), Shape::default());
        self.boxes.resize(list.len(), None);
        self.instances.resize(list.len() * INSTANCE_BYTES, 0);
        let (positions, bases) = self.instances.split_at_mut(list.len() * POSITION_BYTES);
        // 每块拿到不重叠的输出区间。矩阵仍写回绘制项供阴影和可见性诊断读取。
        let update = |items: &mut [crate::draw::DrawItem],
                      rows: &[(u32, u32)],
                      boxes: &mut [Option<Bounds>],
                      shapes: &mut [Shape],
                      positions: &mut [u8],
                      bases: &mut [u8]| {
            let mut changed_basis = false;
            for (((((item, &(group, row)), bounds), shape), position), record) in items
                .iter_mut()
                .zip(rows)
                .zip(boxes)
                .zip(shapes)
                .zip(positions.chunks_exact_mut(POSITION_BYTES))
                .zip(bases.chunks_exact_mut(BASIS_BYTES))
            {
                let tr = &transforms[group as usize][row as usize];
                let rotation = tr.rotation.map(f32::to_bits);
                let scale = tr.scale.map(f32::to_bits);
                if first || shape.rotation != rotation || shape.scale != scale {
                    item.transform = model_matrix(tr);
                    let mut basis = item.transform;
                    basis[12..15].fill(0.0);
                    *shape = Shape {
                        rotation,
                        scale,
                        origin: instance_bounds(&local, basis),
                    };
                    pack_instance(position, record, item);
                    changed_basis = true;
                } else {
                    item.transform[12..15].copy_from_slice(&tr.position);
                    for (word, x) in position.chunks_exact_mut(4).zip(tr.position) {
                        word.copy_from_slice(&x.to_le_bytes());
                    }
                }
                *bounds = shape.translated(tr.position);
            }
            changed_basis
        };
        markers.mark("mapping");
        let changed_basis = if let Some(pool) = workers.pool_for(list.len()) {
            pool.install(|| {
                (
                    list.items.par_chunks_mut(CHUNK),
                    self.rows.par_chunks(CHUNK),
                    self.boxes.par_chunks_mut(CHUNK),
                    self.shapes.par_chunks_mut(CHUNK),
                    positions.par_chunks_mut(CHUNK * POSITION_BYTES),
                    bases.par_chunks_mut(CHUNK * BASIS_BYTES),
                )
                    .into_par_iter()
                    .map(|(items, rows, boxes, shapes, positions, bases)| {
                        workers.mark();
                        update(items, rows, boxes, shapes, positions, bases)
                    })
                    // 不可短路，每块都要写完本帧的平移和包围盒。
                    .reduce(|| false, |a, b| a | b)
            })
        } else {
            update(
                &mut list.items,
                &self.rows,
                &mut self.boxes,
                &mut self.shapes,
                positions,
                bases,
            )
        };
        self.positions_only = !changed_basis;
        markers.mark("rigid");
        visibility.regroup(self.boxes.iter().copied());
        markers.mark("clusters");
        true
    }
}
