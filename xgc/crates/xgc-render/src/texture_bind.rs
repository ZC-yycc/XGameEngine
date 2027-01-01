//! 基色贴图的 GPU 绑定：1×1 白纹理兜底 + 每模型贴图绑定组。
//!
//! 所有模型都走同一条采样路径（没贴图就采样白纹理），这样着色器只有一条分支，
//! 也不会因为"有的批次有贴图、有的没有"而多一套管线。

use std::sync::{Arc, OnceLock};

use super::gpu::GpuContext;
use super::texture_data::TextureData;

mod mip;
#[cfg(test)]
mod tests;

/// 基色贴图绑定资源。布局 / 采样器 / 白纹理视图都是 `Send + Sync` 的 wgpu 句柄，
/// 用 `Arc` 包一层后可 `Clone` 交给预取 worker 在后台线程上建绑定组（见 `group_on`）。
/// wgpu 的这些资源类型本身不实现 `Clone`，所以不能直接 derive。
#[derive(Clone)]
pub struct TextureBinding {
    device: std::sync::Weak<wgpu::Device>,
    layout: Arc<wgpu::BindGroupLayout>,
    sampler: Arc<wgpu::Sampler>,
    white_view: Arc<wgpu::TextureView>,
    mip_pipeline: Arc<OnceLock<wgpu::RenderPipeline>>,
    linear_mip_pipeline: Arc<OnceLock<wgpu::RenderPipeline>>,
}

impl TextureBinding {
    pub fn new(context: &GpuContext) -> Self {
        let layout = context
            .device()
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("xgc-texture-layout"),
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
        // 二维纹理放大和缩小时均使用线性过滤。
        let sampler = context.device().create_sampler(&wgpu::SamplerDescriptor {
            label: Some("xgc-texture-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white_view = upload(
            context.device(),
            context.queue(),
            TextureData::white().as_ref(),
        )
        .create_view(&Default::default());
        Self {
            device: Arc::downgrade(&context.device_handle()),
            layout: Arc::new(layout),
            sampler: Arc::new(sampler),
            white_view: Arc::new(white_view),
            mip_pipeline: Arc::default(),
            linear_mip_pipeline: Arc::default(),
        }
    }

    pub(crate) fn belongs_to(&self, context: &GpuContext) -> bool {
        std::ptr::eq(self.device.as_ptr(), context.device())
    }

    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        self.layout.as_ref()
    }

    /// 为一次上传建绑定组；`None` 复用白纹理。
    pub fn group(&self, context: &GpuContext, data: Option<&TextureData>) -> wgpu::BindGroup {
        self.group_on(context.device(), context.queue(), data)
    }

    /// 同 `group`，但直接借用 device / queue。
    ///
    /// 预取 worker 在后台线程上提前上传贴图时只有 `Arc<Device>` / `Arc<Queue>`，
    /// 没有完整 `GpuContext`；这里用到的绑定组布局、采样器与白纹理视图都是
    /// `Send + Sync` 的 wgpu 句柄，可以直接跨线程共享。
    pub(crate) fn group_on(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: Option<&TextureData>,
    ) -> wgpu::BindGroup {
        match data {
            Some(data) => {
                let texture = upload(device, queue, data);
                self.generate_mips(device, queue, &texture);
                let view = texture.create_view(&Default::default());
                create_group(device, self.layout.as_ref(), self.sampler.as_ref(), &view)
            }
            None => create_group(
                device,
                self.layout.as_ref(),
                self.sampler.as_ref(),
                self.white_view.as_ref(),
            ),
        }
    }
}

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, data: &TextureData) -> wgpu::Texture {
    let levels = data.width.max(data.height).ilog2() + 1;
    let mut usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
    if levels > 1 {
        usage |= wgpu::TextureUsages::RENDER_ATTACHMENT;
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("xgc-albedo-texture"),
        size: wgpu::Extent3d {
            width: data.width,
            height: data.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        // albedo 贴图是 sRGB 编码：采样后直接得到线性值，与 .mat 基色同一空间。
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &data.rgba,
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(data.width * 4),
            rows_per_image: Some(data.height),
        },
        wgpu::Extent3d {
            width: data.width,
            height: data.height,
            depth_or_array_layers: 1,
        },
    );
    texture
}

fn create_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("xgc-texture-bind"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}
