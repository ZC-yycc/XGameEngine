//! 顺序实例流。每个四边形只写一次数据，背景与文字共用管线、缓冲和图集绑定。
use crate::{FontAtlas, GpuContext, MeshCache};
use std::{collections::HashMap, sync::Arc};

const STRIDE: usize = 5 * 16;
const LIMIT: usize = 4096;
const IMAGE_BUDGET: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Quad {
    pub rect: [f32; 4],
    pub color: [f32; 4],
    pub border: [f32; 4],
    pub uv: [f32; 4],
    pub radius: f32,
    pub width: f32,
}

struct Run {
    clip: [u32; 4],
    image: Option<Arc<wgpu::BindGroup>>,
    end: u32,
}

#[derive(Clone)]
pub(super) struct Image {
    pub width: u32,
    pub height: u32,
    pub binding: Arc<wgpu::BindGroup>,
}

struct Cached {
    image: Option<Image>,
    last: u64,
    bytes: usize,
}

pub(super) struct UiBatch {
    pub format: wgpu::TextureFormat,
    overlay: wgpu::RenderPipeline,
    image: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    nearest: wgpu::Sampler,
    linear: wgpu::Sampler,
    atlas: wgpu::Texture,
    binding: wgpu::BindGroup,
    instances: wgpu::Buffer,
    bytes: Vec<u8>,
    runs: Vec<Run>,
    images: HashMap<String, Cached>,
    resident: usize,
    epoch: u64,
    pub draws: usize,
    #[cfg(test)]
    submissions: usize,
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    texture: &wgpu::Texture,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let view = texture.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("xgc-ui"),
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

fn atlas_texture(device: &wgpu::Device, size: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("xgc-ui-coverage"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

impl UiBatch {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("xgc-ui"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("xgc-ui"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ui.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("xgc-ui"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
            label:Some(entry),layout:Some(&pipeline_layout),
            vertex: wgpu::VertexState{ module:&shader,entry_point:Some("vs"),compilation_options:Default::default(),
                buffers:&[wgpu::VertexBufferLayout{array_stride:STRIDE as u64,step_mode:wgpu::VertexStepMode::Instance,
                    attributes:&wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Float32x4]}]},
            primitive:wgpu::PrimitiveState { topology:wgpu::PrimitiveTopology::TriangleStrip,..Default::default() },
            depth_stencil:None,multisample:Default::default(),
            fragment:Some(wgpu::FragmentState{module:&shader,entry_point:Some(entry),compilation_options:Default::default(),
                targets:&[Some(wgpu::ColorTargetState{format,blend:Some(blend),write_mask:wgpu::ColorWrites::ALL})]}),
            multiview:None, cache:None,
        })
        };
        let overlay = pipeline("overlay", wgpu::BlendState::ALPHA_BLENDING);
        let image = pipeline("image", wgpu::BlendState::REPLACE);
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let nearest = device.create_sampler(&Default::default());
        let atlas = atlas_texture(device, 1);
        let binding = bind(device, &layout, &atlas, &linear);
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-ui-instances"),
            size: (STRIDE * LIMIT) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            format,
            overlay,
            image,
            layout,
            nearest,
            linear,
            atlas,
            binding,
            instances,
            bytes: Vec::with_capacity(STRIDE * 256),
            runs: Vec::new(),
            images: HashMap::new(),
            resident: 0,
            epoch: 0,
            draws: 0,
            #[cfg(test)]
            submissions: 0,
        }
    }

    pub fn advance(&mut self) {
        self.draws = 0;
        self.epoch += 1;
        // 同一个 Renderer 交替绘制场景和设置层，不因下一层没有图片而来回加载。
        self.images.retain(|_, entry| {
            if self.epoch - entry.last <= 2 {
                true
            } else {
                self.resident -= entry.bytes;
                false
            }
        });
    }

    pub fn load(&mut self, gpu: &GpuContext, meshes: &MeshCache, path: &str) -> Option<Image> {
        if let Some(cached) = self.images.get_mut(path) {
            cached.last = self.epoch;
            return cached.image.clone();
        }
        let mut bytes = 0;
        let image = meshes.load_ui_image(path).map(|source| {
            let pixels = source.rgba.as_flattened();
            bytes = pixels.len();
            let texture =
                gpu.create_texture_rgba8("xgc-ui-image", source.width, source.height, pixels);
            Image {
                width: source.width,
                height: source.height,
                binding: Arc::new(bind(gpu.device(), &self.layout, &texture, &self.nearest)),
            }
        });
        // 上传后释放解码副本。大于缓存预算的图片只被当前批次引用。
        if bytes <= IMAGE_BUDGET {
            while self.resident + bytes > IMAGE_BUDGET || self.images.len() >= 512 {
                let oldest = self
                    .images
                    .iter()
                    .min_by_key(|(_, im)| im.last)
                    .unwrap()
                    .0
                    .clone();
                self.resident -= self.images.remove(&oldest).unwrap().bytes;
            }
            self.resident += bytes;
            self.images.insert(
                path.to_owned(),
                Cached {
                    image: image.clone(),
                    last: self.epoch,
                    bytes,
                },
            );
        }
        image
    }

    fn upload(&mut self, gpu: &GpuContext, font: &mut FontAtlas) {
        let size = font.size();
        let dirty = font.take_dirty();
        let [x, y, r, b] = if self.atlas.width() != size {
            self.atlas = atlas_texture(gpu.device(), size);
            self.binding = bind(gpu.device(), &self.layout, &self.atlas, &self.linear);
            [0, 0, size, size]
        } else if let Some(rect) = dirty {
            rect
        } else {
            return;
        };
        gpu.queue().write_texture(
            wgpu::ImageCopyTexture {
                texture: &self.atlas,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            font.pixels(),
            wgpu::ImageDataLayout {
                offset: (y * size + x) as u64,
                bytes_per_row: Some(size),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: r - x,
                height: b - y,
                depth_or_array_layers: 1,
            },
        );
    }
}

pub(super) struct Frame<'a> {
    pub gpu: &'a GpuContext,
    pub target: &'a wgpu::Texture,
    pub batch: &'a mut UiBatch,
}

impl Frame<'_> {
    pub fn push(
        &mut self,
        quad: Quad,
        clip: [u32; 4],
        image: Option<&Arc<wgpu::BindGroup>>,
        font: Option<&mut FontAtlas>,
    ) {
        let batch = &mut self.batch;
        let params = [
            quad.radius,
            quad.width,
            self.target.width() as f32,
            self.target.height() as f32,
        ];
        for values in [quad.rect, quad.color, quad.border, quad.uv, params] {
            for v in values {
                batch.bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let end = (batch.bytes.len() / STRIDE) as u32;
        if let Some(run) = batch.runs.last_mut().filter(|run| {
            run.clip == clip
                && match (&run.image, image) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        }) {
            run.end = end;
        } else {
            batch.runs.push(Run {
                clip,
                image: image.cloned(),
                end,
            });
        }
        if end as usize == LIMIT {
            self.flush(font);
        }
    }

    // write_buffer / write_texture 排在下一次 submit 之前。换页和分段都先提交旧数据，
    // 再复用缓冲，完全由队列保证读写顺序，CPU 不等待 GPU。
    pub fn flush(&mut self, font: Option<&mut FontAtlas>) {
        let batch = &mut self.batch;
        if batch.runs.is_empty() {
            return;
        }
        if let Some(font) = font {
            batch.upload(self.gpu, font);
        }
        self.gpu
            .queue()
            .write_buffer(&batch.instances, 0, &batch.bytes);
        let view = self.target.create_view(&Default::default());
        let mut encoder =
            self.gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("xgc-ui"),
                });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("xgc-ui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_vertex_buffer(0, batch.instances.slice(..batch.bytes.len() as u64));
            let mut start = 0;
            let mut image = None;
            for run in &batch.runs {
                let textured = run.image.is_some();
                if image != Some(textured) {
                    pass.set_pipeline(if textured {
                        &batch.image
                    } else {
                        &batch.overlay
                    });
                    image = Some(textured);
                }
                pass.set_bind_group(0, run.image.as_deref().unwrap_or(&batch.binding), &[]);
                let [x, y, w, h] = run.clip;
                pass.set_scissor_rect(x, y, w, h);
                pass.draw(0..4, start..run.end);
                start = run.end;
            }
        }
        self.gpu.queue().submit(Some(encoder.finish()));
        #[cfg(test)]
        {
            batch.submissions += 1;
        }
        batch.draws += batch.runs.len();
        batch.runs.clear();
        batch.bytes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GpuResource, Renderer, ResourceDesc, ResourceUsage};
    use xgc_world::{UiElement, UiLayout, World};

    #[test]
    fn ui_batches_by_layer_and_bounds_staging_memory() {
        let gpu = GpuContext::headless().unwrap();
        let desc = ResourceDesc::texture2d(
            "batch",
            "rgba8unorm-srgb",
            128,
            64,
            vec![ResourceUsage::ColorAttachment],
        );
        let GpuResource::Texture(target) = gpu.create_resource(&desc).unwrap() else {
            unreachable!()
        };
        let mut renderer = Renderer::new(MeshCache::new("."));
        let mut world = World::new();
        for i in 0..12 {
            world.spawn((
                UiElement {
                    offset_min: [i as f32 * 10., 0.],
                    offset_max: [i as f32 * 10. + 10., 40.],
                    background: [1.; 4],
                    text: "J".into(),
                    ..Default::default()
                },
                UiLayout::default(),
            ));
        }
        for n in 1..=3 {
            let logical = renderer
                .render_ui(&gpu, &target, &world, &Default::default())
                .unwrap();
            assert_eq!(logical, 24);
            let batch = renderer.ui_batch.as_mut().unwrap();
            assert_eq!(batch.submissions, n);
            assert!(batch.bytes.is_empty() && batch.runs.is_empty());
            assert!(renderer.font.as_mut().unwrap().take_dirty().is_none());
        }
        let batch = renderer.ui_batch.as_mut().unwrap();
        let mut frame = Frame {
            gpu: &gpu,
            target: &target,
            batch,
        };
        for _ in 0..=LIMIT {
            frame.push(
                Quad {
                    rect: [0., 0., 1., 1.],
                    ..Default::default()
                },
                [0, 0, 128, 64],
                None,
                None,
            );
        }
        assert_eq!(frame.batch.bytes.len(), STRIDE);
        frame.flush(None);
        assert_eq!(frame.batch.submissions, 5);
        assert_eq!(frame.batch.instances.size(), (LIMIT * STRIDE) as u64);
    }
}
