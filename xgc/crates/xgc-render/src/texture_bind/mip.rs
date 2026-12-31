//! 上传时在独立的单层、单级视图间生成完整的 mip 链。
use super::{create_group, TextureBinding};

impl TextureBinding {
    pub(crate) fn generate_mips(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) {
        self.generate_layer_mips(device, queue, texture, 0..texture.depth_or_array_layers());
    }

    pub(crate) fn generate_layer_mips(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        layers: impl IntoIterator<Item = u32>,
    ) {
        let levels = texture.mip_level_count();
        if levels == 1 {
            return;
        }
        let format = texture.format();
        let pipeline = if format == wgpu::TextureFormat::Rgba8UnormSrgb {
            &self.mip_pipeline
        } else {
            &self.linear_mip_pipeline
        }
        .get_or_init(|| self.create_mip_pipeline(device, format));
        let view = |layer, level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("xgc-albedo-mips"),
        });
        for layer in layers {
            let mut source = view(layer, 0);
            for level in 1..levels {
                let bind = create_group(device, self.layout(), &self.sampler, &source);
                let target = view(layer, level);
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("xgc-albedo-downsample"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &target,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.draw(0..3, 0..1);
                }
                source = target;
            }
        }
        queue.submit([encoder.finish()]);
    }

    fn create_mip_pipeline(
        &self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("xgc-albedo-mips"),
            source: wgpu::ShaderSource::Wgsl(include_str!("mip.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("xgc-albedo-mip-layout"),
            bind_group_layouts: &[self.layout()],
            push_constant_ranges: &[],
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("xgc-albedo-mip-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview: None,
            cache: None,
        })
    }
}
