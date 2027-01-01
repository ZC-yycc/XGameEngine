//! 每个视口独立保存上一帧刚体姿态。只把发生相对运动的表面送入运动附件。
use std::collections::HashMap;
use std::sync::Arc;

use super::super::camera::{mul, Mat4};
use crate::draw::DrawList;
use crate::{GpuContext, GpuMeshCache, MeshCache};
use xgc_base::EntityId;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(crate) struct Geometry<'a> {
    pub list: &'a DrawList,
    pub cpu: &'a MeshCache,
    pub gpu: &'a GpuMeshCache,
    pub projection: Mat4,
}

struct Pose {
    entity: EntityId,
    model: Arc<str>,
    matrix: Mat4,
}

#[derive(Default)]
pub(super) struct Motion {
    previous: Vec<Pose>,
    current: Vec<Pose>,
    bytes: Vec<u8>,
    surface: Option<Surface>,
}

struct Surface {
    size: (u32, u32),
    view: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    bind: wgpu::BindGroup,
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
        let mut groups: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        let mut old = 0;
        self.current.clear();
        // DrawList 按持久编号排好序。并排推进，避免删除、重排、模型或 LOD 切换串用姿态。
        for item in &geometry.list.items {
            if item.pose.is_some()
                || item.animation.is_some()
                || item.animated_morph.is_some()
                || !item.morph_weights.is_empty()
            {
                continue;
            }
            while old < self.previous.len() && self.previous[old].entity < item.entity {
                old += 1;
            }
            if let Some(last) = self.previous.get(old) {
                if frame.previous.is_some()
                    && last.entity == item.entity
                    && last.matrix != item.transform
                    && last.model == item.model
                {
                    groups
                        .entry(&item.model)
                        .or_default()
                        .push((self.current.len(), old));
                }
            }
            self.current.push(Pose {
                entity: item.entity,
                model: item.model.clone(),
                matrix: item.transform,
            });
        }
        self.bytes.clear();
        let mut draws = Vec::with_capacity(groups.len());
        if let Some(projection) = frame.previous {
            let mut groups: Vec<_> = groups.into_iter().collect();
            groups.sort_unstable_by_key(|(_, rows)| rows[0].0);
            for (key, rows) in groups {
                let Some(mesh) = geometry.gpu.get(key) else {
                    continue;
                };
                if geometry.cpu.resident(key).is_none_or(|m| m.morph.is_some()) {
                    continue;
                }
                let start = (self.bytes.len() / 128) as u32;
                for (now, prior) in rows {
                    let old_clip = mul(projection, self.previous[prior].matrix);
                    for matrix in [self.current[now].matrix, old_clip] {
                        self.bytes
                            .extend_from_slice(matrix.map(f32::to_le_bytes).as_flattened());
                    }
                }
                draws.push((mesh, start..(self.bytes.len() / 128) as u32));
            }
        }
        std::mem::swap(&mut self.current, &mut self.previous);
        if draws.is_empty() {
            return None;
        }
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
        let mut camera = [0_f32; 20];
        camera[..16].copy_from_slice(&geometry.projection);
        camera[16..18].copy_from_slice(&[1. / frame.size.0 as f32, 1. / frame.size.1 as f32]);
        camera[18..].copy_from_slice(&frame.jitter);
        gpu.queue().write_buffer(
            &surface.camera,
            0,
            camera.map(f32::to_le_bytes).as_flattened(),
        );
        gpu.queue().write_buffer(&surface.instances, 0, &self.bytes);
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
        pass.set_pipeline(&surface.pipeline);
        pass.set_bind_group(0, &surface.bind, &[]);
        pass.set_vertex_buffer(1, surface.instances.slice(..));
        for (mesh, range) in draws {
            pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
            if let Some(index) = &mesh.index_buffer {
                index.bind(&mut pass);
                pass.draw_indexed(0..mesh.indices, 0, range);
            } else {
                pass.draw(0..mesh.vertices, range);
            }
        }
        Some(&surface.view)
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

impl Surface {
    fn new(device: &wgpu::Device, size: (u32, u32), samples: u32, len: u64) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("xgc-rigid-motion"),
            source: wgpu::ShaderSource::Wgsl(include_str!("motion.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("xgc-rigid-motion"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[
                    wgpu::VertexBufferLayout {
                        array_stride: 12,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                    },
                    wgpu::VertexBufferLayout {
                        array_stride: 128,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4,
                            5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4
                        ],
                    },
                ],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Equal,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview: None,
            cache: None,
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-motion-camera"),
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("xgc-motion-camera"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        Self {
            size,
            pipeline,
            camera,
            bind,
            instances: instances(device, len),
            view: target(device, size, samples),
        }
    }
}
