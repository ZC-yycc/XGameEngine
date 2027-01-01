//! 刚体、变形顶点和骨骼帧共用深度与相机。仅在实际遇到某种组合时创建管线。
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Path {
    Rigid,
    Shape,
    Bones,
    ToBones,
    FromBones,
}

pub(super) struct Program {
    pub pipeline: wgpu::RenderPipeline,
    pub bind: wgpu::BindGroup,
}

impl Surface {
    pub(super) fn pipeline(
        device: &wgpu::Device,
        samples: u32,
        camera: &wgpu::Buffer,
        path: Path,
        skin: Option<&SkinnedPipeline>,
    ) -> Program {
        let (entry, count) = match path {
            Path::Rigid => ("vs", 2),
            Path::Shape => ("vs_morph", 3),
            Path::Bones => ("vs_bones", 5),
            Path::ToBones => ("vs_to_bones", 5),
            Path::FromBones => ("vs_from_bones", 5),
        };
        let source = if count == 5 {
            concat!(
                include_str!("../../skin_vertex.wgsl"),
                include_str!("../motion.wgsl"),
                include_str!("bones.wgsl")
            )
        } else {
            include_str!("../motion.wgsl")
        };
        let layout = (count == 5).then(|| {
            let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("xgc-motion-camera"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(144),
                    },
                    count: None,
                }],
            });
            let joints = &skin.unwrap().program.joints_layout;
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("xgc-motion-bones"),
                bind_group_layouts: &[&camera_layout, joints, joints],
                push_constant_ranges: &[],
            })
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("xgc-rigid-motion"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let buffers = [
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
            wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![9 => Float32x3],
            },
            wgpu::VertexBufferLayout {
                array_stride: 8,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![10 => Uint16x4],
            },
            wgpu::VertexBufferLayout {
                array_stride: 16,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![11 => Float32x4],
            },
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("xgc-rigid-motion"),
            layout: layout.as_ref(),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                buffers: &buffers[..count],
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
                entry_point: Some(if count > 2 { "fs_morph" } else { "fs" }),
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
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("xgc-motion-camera"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        Program { pipeline, bind }
    }

    pub(super) fn new(device: &wgpu::Device, size: (u32, u32), samples: u32, len: u64) -> Self {
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-motion-camera"),
            size: 144,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            size,
            programs: std::array::from_fn(|_| None),
            camera,
            instances: instances(device, len),
            view: target(device, size, samples),
        }
    }
}
