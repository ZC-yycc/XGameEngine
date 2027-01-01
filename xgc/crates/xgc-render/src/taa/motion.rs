//! 每个视口独立保存上一帧姿态、形变位置与关节矩阵。只把发生相对运动的表面送入运动附件。
use std::collections::HashMap;
use std::sync::Arc;

use self::{
    draw::Draw,
    history::{Capture, Pose, Source},
    pipeline::{Path, Program},
};
use super::super::camera::{mul, Mat4};
use crate::draw::DrawList;
use crate::morph;
use crate::skinned::{arena::UniformArena, GpuSkinMesh, GpuSkinMeshCache, SkinnedPipeline};
mod draw;
mod history;
mod pipeline;
use crate::{GpuContext, GpuMeshCache, MeshCache};
use xgc_base::EntityId;

#[cfg(test)]
mod tests;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(crate) struct Geometry<'a> {
    pub list: &'a DrawList,
    pub cpu: &'a MeshCache,
    pub gpu: &'a GpuMeshCache,
    pub skin_rows: &'a [usize],
    pub skins: &'a GpuSkinMeshCache,
    pub skinned: Option<&'a SkinnedPipeline>,
    pub projection: Mat4,
}

fn write_instance(bytes: &mut Vec<u8>, now: Mat4, previous: Mat4) {
    for matrix in [now, previous] {
        bytes.extend_from_slice(matrix.map(f32::to_le_bytes).as_flattened());
    }
}

#[derive(Default)]
pub(super) struct Motion {
    previous: Vec<Pose>,
    current: Vec<Pose>,
    positions: Option<wgpu::Buffer>,
    joints: Option<UniformArena>,
    bytes: Vec<u8>,
    surface: Option<Surface>,
}

struct Surface {
    size: (u32, u32),
    view: wgpu::TextureView,
    programs: [Option<Program>; 5],
    camera: wgpu::Buffer,
    instances: wgpu::Buffer,
}

pub(super) struct Frame<'a> {
    pub geometry: Geometry<'a>,
    pub previous: Option<Mat4>,
    pub depth: &'a wgpu::TextureView,
    pub size: (u32, u32),
    pub samples: u32,
    pub jitter: [f32; 2],
}

impl Motion {
    pub fn forget(&mut self) {
        self.previous.clear();
        self.current.clear();
    }

    pub fn rebase(&mut self, delta: [f64; 3]) {
        // 上帧投影已经平移到当前邻域，模型平移列必须做相反的变换。
        for old in &mut self.previous {
            for (x, d) in old.matrix[12..15].iter_mut().zip(delta) {
                *x = (f64::from(*x) - d) as f32;
            }
        }
    }

    pub fn encode(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: Frame<'_>,
    ) -> Option<&wgpu::TextureView> {
        let geometry = frame.geometry;
        #[derive(Default)]
        struct Group {
            rows: Vec<(usize, usize)>,
            animated: bool,
        }
        let mut groups: HashMap<&str, Group> = HashMap::new();
        let mut old = 0;
        let mut capture = Capture::default();
        let limit = gpu.device().limits().max_buffer_size;
        self.current.clear();
        // DrawList 按持久编号排好序。并排推进，避免删除、重排、模型或 LOD 切换串用姿态。
        for (index, item) in geometry.list.items.iter().enumerate() {
            let Some(pose) = capture.record(&geometry, index, limit) else {
                continue;
            };
            while old < self.previous.len() && self.previous[old].entity < item.entity {
                old += 1;
            }
            if let Some(last) = self.previous.get(old) {
                if frame.previous.is_some()
                    && last.entity == item.entity
                    && pose.moved(last)
                    && last.model == item.model
                {
                    let group = groups.entry(&item.model).or_default();
                    group.animated |=
                        !matches!((pose.source(), last.source()), (Source::Base, Source::Base));
                    group.rows.push((self.current.len(), old));
                }
            }
            self.current.push(pose);
        }
        self.bytes.clear();
        let mut draws = Vec::with_capacity(groups.len());
        if let Some(projection) = frame.previous {
            let mut groups: Vec<_> = groups.into_iter().collect();
            groups.sort_unstable_by_key(|(_, g)| g.rows[0].0);
            for (key, Group { rows, animated }) in groups {
                if animated {
                    for (now, prior) in rows {
                        let current = &self.current[now];
                        let old = &self.previous[prior];
                        let instance = (self.bytes.len() / 128) as u32;
                        if let Some(draw) =
                            Draw::deform(&geometry, current, old, self.positions.as_ref(), instance)
                        {
                            write_instance(&mut self.bytes, current.matrix, old.matrix);
                            draws.push(draw);
                        }
                    }
                    continue;
                }
                let Some(mesh) = geometry.gpu.get(key) else {
                    continue;
                };
                let start = (self.bytes.len() / 128) as u32;
                for (now, prior) in rows {
                    write_instance(
                        &mut self.bytes,
                        self.current[now].matrix,
                        mul(projection, self.previous[prior].matrix),
                    );
                }
                draws.push(Draw::rigid(mesh, start..(self.bytes.len() / 128) as u32));
            }
        }
        std::mem::swap(&mut self.current, &mut self.previous);
        let active = !draws.is_empty();
        if active {
            let device = gpu.device();
            let len = self.bytes.len() as u64;
            let surface = self
                .surface
                .get_or_insert_with(|| Surface::new(device, frame.size, frame.samples, len));
            if surface.size != frame.size {
                surface.size = frame.size;
                surface.view = target(device, frame.size, frame.samples);
            }
            if surface.instances.size() < len {
                surface.instances = instances(device, len);
            }
            let mut camera = [0_f32; 36];
            camera[..16].copy_from_slice(&geometry.projection);
            camera[16..18].copy_from_slice(&[1. / frame.size.0 as f32, 1. / frame.size.1 as f32]);
            camera[18..20].copy_from_slice(&frame.jitter);
            camera[20..].copy_from_slice(&frame.previous.unwrap());
            gpu.queue().write_buffer(
                &surface.camera,
                0,
                camera.map(f32::to_le_bytes).as_flattened(),
            );
            gpu.queue().write_buffer(&surface.instances, 0, &self.bytes);
            for draw in &draws {
                surface.programs[draw.path as usize].get_or_insert_with(|| {
                    Surface::pipeline(
                        device,
                        frame.samples,
                        &surface.camera,
                        draw.path,
                        geometry.skinned,
                    )
                });
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("xgc-rigid-motion-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &surface.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: frame.depth,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                timestamp_writes: gpu.pass_timestamps("xgc-rigid-motion-pass"),
                occlusion_query_set: None,
            });
            pass.set_vertex_buffer(1, surface.instances.slice(..));
            let mut active_path = None;
            for draw in draws {
                if active_path != Some(draw.path) {
                    let program = surface.programs[draw.path as usize].as_ref().unwrap();
                    pass.set_pipeline(&program.pipeline);
                    pass.set_bind_group(0, &program.bind, &[]);
                    active_path = Some(draw.path);
                }
                draw.render(&mut pass, &geometry, self.joints.as_ref());
            }
        }
        capture.save(gpu, encoder, &geometry, self);
        active.then(|| &self.surface.as_ref().unwrap().view)
    }
}

fn instances(device: &wgpu::Device, len: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("xgc-motion-instances"),
        size: len.next_power_of_two().min(device.limits().max_buffer_size),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(super) fn target(device: &wgpu::Device, size: (u32, u32), samples: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("xgc-motion"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}
