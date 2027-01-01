use super::{DrawList, PaintStats, STRIDE};
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// 绑定的纹理视图与绘制器同源。绘制列表借用实际对象，禁止通过可复用的整数槽找图。
pub struct Image {
    owner: Arc<()>,
    binding: wgpu::BindGroup,
}

pub struct Painter {
    owner: Arc<()>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    solid: wgpu::BindGroup,
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

fn binding(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    texture: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = texture.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ui-image"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

impl Painter {
    /// 每个共享设备创建一个，窗口与离屏目标复用管线。
    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            ty,
            visibility: wgpu::ShaderStages::FRAGMENT,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ui-image"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // 纯色分支不采样；提供合法的占位绑定让线条和矩形共用管线。
        let solid = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui-solid"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let solid = binding(device, &layout, &sampler, &solid);
        Self {
            owner: Arc::new(()),
            layout,
            sampler,
            solid,
            pipelines: Vec::new(),
        }
    }

    pub fn bind(&self, device: &wgpu::Device, texture: &wgpu::Texture) -> Result<Image, String> {
        if !texture
            .usage()
            .contains(wgpu::TextureUsages::TEXTURE_BINDING)
            || texture.sample_count() != 1
            || texture.dimension() != wgpu::TextureDimension::D2
            || texture.depth_or_array_layers() != 1
            || !supported(texture.format())
        {
            return Err("Use a sampleable, resolved 2D sRGB image.".into());
        }
        Ok(Image {
            owner: self.owner.clone(),
            binding: binding(device, &self.layout, &self.sampler, texture),
        })
    }

    /// 只记录绘制命令。调用方负责提交和可选的截图读回。
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        list: &DrawList<'_>,
    ) -> Result<PaintStats, String> {
        let format = target.format();
        if !supported(format)
            || target.sample_count() != 1
            || target.dimension() != wgpu::TextureDimension::D2
            || target.depth_or_array_layers() != 1
            || target.mip_level_count() != 1
            || !target
                .usage()
                .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
            || [target.width(), target.height()] != list.size()
        {
            return Err("Use an sRGB editor target matching the drawing size.".into());
        }
        if list
            .batches
            .iter()
            .filter_map(|b| b.image)
            .any(|i| !Arc::ptr_eq(&self.owner, &i.owner))
        {
            return Err("Bind all images with the same editor painter.".into());
        }
        let stats = list.stats();
        if stats.vertex_bytes as u64 > device.limits().max_buffer_size
            || stats.vertices > u32::MAX as usize
        {
            return Err("The drawing exceeds the graphics buffer limit.".into());
        }
        if !self.pipelines.iter().any(|(f, _)| *f == format) {
            self.pipelines
                .push((format, pipeline(device, &self.layout, format)));
        }
        let view = target.create_view(&Default::default());
        // 每次录制有独立内容。同一提交内的多个窗口或截图不会覆盖前一次录制的顶点。
        let vertices = (!list.bytes.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ui-vertices"),
                contents: &list.bytes,
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ui-composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some(buffer) = &vertices {
            let (_, pipeline) = self.pipelines.iter().find(|(f, _)| *f == format).unwrap();
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, buffer.slice(..));
            for batch in &list.batches {
                let [w, h] = batch.clip.size();
                pass.set_scissor_rect(batch.clip.min[0], batch.clip.min[1], w, h);
                pass.set_bind_group(0, batch.image.map_or(&self.solid, |img| &img.binding), &[]);
                pass.draw(batch.vertices.clone(), 0..1);
            }
        }
        Ok(stats)
    }
}

fn supported(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Bgra8UnormSrgb
    )
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ui-composite"),
        source: wgpu::ShaderSource::Wgsl(include_str!("draw.wgsl").into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ui-composite"),
        bind_group_layouts: &[layout],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
        label:Some("ui-composite"),layout:Some(&layout),
        vertex:wgpu::VertexState{
            module:&shader,entry_point:Some("vs"),compilation_options:Default::default(),
            buffers:&[wgpu::VertexBufferLayout{array_stride:STRIDE as u64,step_mode:wgpu::VertexStepMode::Vertex,
            attributes:&wgpu::vertex_attr_array![0=>Float32x2,1=>Float32x2,2=>Float32x2,3=>Unorm8x4]}],
        },
        fragment:Some(wgpu::FragmentState{
            module:&shader,entry_point:Some("fs"),compilation_options:Default::default(),
            targets:&[Some(wgpu::ColorTargetState{format,blend:Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),write_mask:wgpu::ColorWrites::ALL})]
        }),
        primitive:Default::default(),depth_stencil:None,multisample:Default::default(),multiview:None,cache:None,
    })
}

impl crate::native::Frame<'_> {
    pub fn paint(
        &mut self,
        painter: &mut Painter,
        list: &DrawList<'_>,
    ) -> Result<PaintStats, String> {
        painter.encode(self.gpu.device(), self.encoder, self.target, list)
    }
}
