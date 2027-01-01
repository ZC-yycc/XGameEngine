//! 同一绑定的前段存所有矩阵的第四列，后段存每项其余三列、基色和材质。
//! 相邻两代仅平移时，只写前段。CPU 始终保留可随时完整提交的两段。
use super::{instance_buffer_capacity, DrawItem, GpuContext, RenderWorkers};
use crate::workers::CHUNK;
use rayon::prelude::*;

pub(crate) const POSITION_BYTES: usize = 16;
pub(crate) const BASIS_BYTES: usize = 80;
pub(crate) const INSTANCE_BYTES: usize = POSITION_BYTES + BASIS_BYTES;

pub(crate) fn pack_instance(position: &mut [u8], basis: &mut [u8], item: &DrawItem) {
    // 固定长度的连续字段直接写到各自的区间，保留 GPU 协议的小端字节序。
    let matrix = item.transform.map(f32::to_le_bytes);
    position.copy_from_slice(matrix[12..].as_flattened());
    basis[..48].copy_from_slice(matrix[..12].as_flattened());
    basis[48..64].copy_from_slice(item.color.map(f32::to_le_bytes).as_flattened());
    let tail = [
        item.metallic,
        item.roughness,
        item.surface[0],
        item.surface[1],
    ];
    basis[64..].copy_from_slice(tail.map(f32::to_le_bytes).as_flattened());
}

pub(super) fn pack_group<'a>(
    scratch: &'a mut Vec<u8>,
    instances: &[&DrawItem],
    workers: &RenderWorkers,
) -> &'a [u8] {
    scratch.resize(instances.len() * INSTANCE_BYTES, 0);
    let (positions, bases) = scratch.split_at_mut(instances.len() * POSITION_BYTES);
    let pack = |positions: &mut [u8], bases: &mut [u8], items: &[&DrawItem]| {
        for ((position, basis), item) in positions
            .chunks_exact_mut(POSITION_BYTES)
            .zip(bases.chunks_exact_mut(BASIS_BYTES))
            .zip(items)
        {
            pack_instance(position, basis, item);
        }
    };
    if let Some(pool) = workers.pool_for(instances.len()) {
        pool.install(|| {
            positions
                .par_chunks_mut(POSITION_BYTES * CHUNK)
                .zip(bases.par_chunks_mut(BASIS_BYTES * CHUNK))
                .zip(instances.par_chunks(CHUNK))
                .for_each(|((positions, bases), items)| {
                    workers.mark();
                    pack(positions, bases, items);
                });
        });
    } else {
        pack(positions, bases, instances);
    }
    scratch
}

pub(super) struct InstanceSlot {
    buffer: wgpu::Buffer,
    pub bind: wgpu::BindGroup,
    bound: u64,
}

impl InstanceSlot {
    fn bind(
        context: &GpuContext,
        layout: &wgpu::BindGroupLayout,
        buffer: &wgpu::Buffer,
        bound: u64,
    ) -> wgpu::BindGroup {
        // WGSL 用 arrayLength 求第二段起点。绑定只覆盖有效记录，不能含幂次分配的余量。
        context
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("xgc-instanced-models-bind"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(bound),
                    }),
                }],
            })
    }

    pub(super) fn upload(
        slots: &mut Vec<Option<Self>>,
        index: usize,
        context: &GpuContext,
        layout: &wgpu::BindGroupLayout,
        bytes: &[u8],
        only_positions: bool,
    ) -> usize {
        let need = bytes.len() as u64;
        if slots.len() <= index {
            slots.resize_with(index + 1, || None);
        }
        let cached = &mut slots[index];
        if let Some(slot) = cached.as_mut().filter(|s| s.buffer.size() >= need) {
            let data = if slot.bound != need {
                slot.bind = Self::bind(context, layout, &slot.buffer, need);
                slot.bound = need;
                bytes
            } else if only_positions {
                &bytes[..bytes.len() / INSTANCE_BYTES * POSITION_BYTES]
            } else {
                bytes
            };
            context.queue().write_buffer(&slot.buffer, 0, data);
            return data.len();
        }
        let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-instanced-models-buffer"),
            size: instance_buffer_capacity(need),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = Self::bind(context, layout, &buffer, need);
        context.queue().write_buffer(&buffer, 0, bytes);
        *cached = Some(Self {
            buffer,
            bind,
            bound: need,
        });
        bytes.len()
    }
}
