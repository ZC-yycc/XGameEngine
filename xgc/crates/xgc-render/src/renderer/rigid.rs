//! 单模型批次只改变换时，复用已按持久 ID 排序的绘制项和合成后的材质。

use super::{MeshRenderer, StaticDrawCache, World};
use crate::camera::model_matrix;
use crate::instanced::{pack_instance, INSTANCE_BYTES};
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
        workers: &RenderWorkers,
        visibility: &mut Visibility,
        markers: &mut super::CpuMarkers,
    ) -> bool {
        // 只有已建空间分组的大批次、无形变模型才能直接生成整条实例流。
        let Some(local) = visibility.local_bounds() else {
            return false;
        };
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
        self.shapes.resize(list.len(), Shape::default());
        self.boxes.resize(list.len(), None);
        self.instances.resize(list.len() * INSTANCE_BYTES, 0);
        // 每块拿到不重叠的输出区间。矩阵仍写回绘制项供阴影和可见性诊断读取。
        let update = |items: &mut [crate::draw::DrawItem],
                      rows: &[(u32, u32)],
                      boxes: &mut [Option<Bounds>],
                      shapes: &mut [Shape],
                      bytes: &mut [u8]| {
            for ((((item, &(group, row)), bounds), shape), record) in items
                .iter_mut()
                .zip(rows)
                .zip(boxes)
                .zip(shapes)
                .zip(bytes.chunks_exact_mut(INSTANCE_BYTES))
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
                    pack_instance(record, item);
                } else {
                    item.transform[12..15].copy_from_slice(&tr.position);
                    for (word, x) in record[48..60].chunks_exact_mut(4).zip(tr.position) {
                        word.copy_from_slice(&x.to_le_bytes());
                    }
                }
                *bounds = shape.translated(tr.position);
            }
        };
        markers.mark("mapping");
        if let Some(pool) = workers.pool_for(list.len()) {
            pool.install(|| {
                (
                    list.items.par_chunks_mut(CHUNK),
                    self.rows.par_chunks(CHUNK),
                    self.boxes.par_chunks_mut(CHUNK),
                    self.shapes.par_chunks_mut(CHUNK),
                    self.instances.par_chunks_mut(CHUNK * INSTANCE_BYTES),
                )
                    .into_par_iter()
                    .for_each(|(items, rows, boxes, shapes, bytes)| {
                        workers.mark();
                        update(items, rows, boxes, shapes, bytes);
                    });
            });
        } else {
            update(
                &mut list.items,
                &self.rows,
                &mut self.boxes,
                &mut self.shapes,
                &mut self.instances,
            );
        }
        markers.mark("rigid");
        visibility.regroup(self.boxes.iter().copied());
        markers.mark("clusters");
        self.bounds = None;
        self.versions.clear();
        self.versions
            .extend(world.archetype_versions::<MeshRenderer>());
        true
    }
}
