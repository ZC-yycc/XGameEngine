//! wgpu 资源创建层：把 CPU 侧的 `ResourceDesc` 变成真实纹理 / 缓冲。
//!
//! 这一层只负责设备与资源；pass 录制 / 管线 / 着色器在下一刀。无 GPU 的环境
//! 里 `GpuContext::headless()` 返回错误，调用方自行降级，测试里按"无适配器则跳过"处理。

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use super::draw::DrawList;
use super::mesh::{builtin_mesh, Mesh};
use super::{ResourceDesc, ResourceKind, ResourceTable, ResourceUsage};

mod timestamps;
pub use timestamps::GpuPassTiming;
use timestamps::TimestampCapture;

#[derive(Debug)]
pub enum GpuError {
    NoAdapter(String),
    RequestDevice(String),
    UnsupportedFormat(String),
    UnsupportedUsage(String),
    Readback(String),
    Pipeline(String),
    Mesh(String),
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter(message) => write!(f, "没有可用的 GPU 适配器：{message}"),
            Self::RequestDevice(message) => write!(f, "创建 GPU 设备失败：{message}"),
            Self::UnsupportedFormat(format) => write!(f, "不支持的渲染格式：{format}"),
            Self::UnsupportedUsage(resource) => {
                write!(f, "资源 {resource} 的用途无法映射到 wgpu")
            }
            Self::Readback(message) => write!(f, "GPU 回读失败：{message}"),
            Self::Pipeline(message) => write!(f, "GPU 管线错误：{message}"),
            Self::Mesh(message) => write!(f, "网格加载失败：{message}"),
        }
    }
}

impl std::error::Error for GpuError {}

pub struct GpuContext {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    adapter_info: wgpu::AdapterInfo,
    /// 场景 pass 的 MSAA 采样数（见 `msaa::preferred_sample_count`）。适配器在
    /// `headless` 时能直接问，编辑器 / 播放器复用外部设备时由调用方算好传进来。
    scene_sample_count: u32,
    timestamps: Option<TimestampCapture>,
}

impl GpuContext {
    /// 运行时实窗和无头取证共用选择顺序。Windows 上 wgpu 23 先枚举 Vulkan，
    /// HighPerformance 再按设备类型稳定排序。此时独显已是全量枚举的首选，
    /// 不必为未使用的后端创建实例。若只见核显或无可用表面，仍跨后端选卡。
    pub fn request_adapter<'a>(
        surface: impl Fn(&wgpu::Instance) -> Result<Option<wgpu::Surface<'a>>, wgpu::CreateSurfaceError>,
    ) -> Result<(wgpu::Adapter, Option<wgpu::Surface<'a>>), GpuError> {
        let select = |backends| {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends,
                ..Default::default()
            });
            let target = surface(&instance).map_err(|e| GpuError::NoAdapter(e.to_string()))?;
            let adapter =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: target.as_ref(),
                    force_fallback_adapter: false,
                }))
                .ok_or_else(|| GpuError::NoAdapter("没有匹配的适配器".to_string()))?;
            Ok((adapter, target))
        };
        #[cfg(windows)]
        if let Ok(pair) = select(wgpu::Backends::VULKAN) {
            if pair.0.get_info().device_type == wgpu::DeviceType::DiscreteGpu {
                return Ok(pair);
            }
        }
        select(wgpu::Backends::all())
    }

    pub fn headless() -> Result<Self, GpuError> {
        Self::headless_with_features(wgpu::Features::empty())
    }

    /// 时间戳采集是显式选择。窗口和常规无头宿主使用同一份缺省设备配置。
    pub fn headless_with_timestamps() -> Result<Self, GpuError> {
        Self::headless_with_features(wgpu::Features::TIMESTAMP_QUERY)
    }

    fn headless_with_features(required_features: wgpu::Features) -> Result<Self, GpuError> {
        let (adapter, _) = Self::request_adapter(|_| Ok(None))?;
        let adapter_info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("xgc-device"),
                required_features,
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            },
            None,
        ))
        .map_err(|err| GpuError::RequestDevice(err.to_string()))?;
        let scene_sample_count = super::msaa::preferred_sample_count(&adapter);
        Ok(Self {
            device: Arc::new(device),
            queue: Arc::new(queue),
            adapter_info,
            scene_sample_count,
            timestamps: None,
        })
    }

    // wgpu 的错误作用域属于设备。仅串行化项目资源创建的作用域，绘制和无变化帧不取锁。
    pub(crate) fn checked_creation<T>(
        &self,
        label: &str,
        create: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        static SCOPES: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = SCOPES.lock().map_err(|_| "GPU 校验线程异常，请重建设备")?;
        let device = self.device();
        device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let result = create();
        let validation = pollster::block_on(device.pop_error_scope());
        let memory = pollster::block_on(device.pop_error_scope());
        if let Some(error) = validation.or(memory) {
            return Err(format!("{label}验证失败：{error}"));
        }
        result
    }

    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    /// 这台设备能不能绑 256 槽蒙皮 palette（16 KiB）。
    ///
    /// 编辑器的 egui 窗口可能跑在 `downlevel_webgl2_defaults` 的 GL 后端上，那里的
    /// `max_uniform_buffer_binding_size` 正好是 16 KiB（等于上限、零余量）；再小就必须
    /// 在路由阶段退回 CPU，否则建 bind group 时才会失败。
    pub(crate) fn supports_full_skin_palette(&self) -> bool {
        super::skinned::palette_fits_device(
            self.device.limits().max_uniform_buffer_binding_size as u64,
        )
    }

    /// 复用外部 wgpu 设备（编辑器视口）；Arc 句柄共享同一设备。
    pub fn from_arc(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        adapter_info: wgpu::AdapterInfo,
        scene_sample_count: u32,
    ) -> Self {
        Self {
            device,
            queue,
            adapter_info,
            scene_sample_count,
            timestamps: None,
        }
    }

    /// 场景 pass 的 MSAA 采样数：1 = 关闭（逐字节等同切片前）。
    pub fn scene_sample_count(&self) -> u32 {
        self.scene_sample_count
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// 共享设备句柄：预取 worker 在后台线程上建 GPU 资源用。
    ///
    /// `wgpu::Device` / `wgpu::Queue` 是 `Send + Sync` 的；后台线程用它们建缓冲、
    /// 贴图与绑定组，主线程只在帧边界把资源挂进缓存（见 `prefetch.rs`）。
    pub(crate) fn device_handle(&self) -> Arc<wgpu::Device> {
        Arc::clone(&self.device)
    }

    /// 共享队列句柄：预取 worker 在后台线程上建 GPU 资源用。
    pub(crate) fn queue_handle(&self) -> Arc<wgpu::Queue> {
        Arc::clone(&self.queue)
    }

    pub fn create_texture_rgba8(
        &self,
        label: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> wgpu::Texture {
        let width = width.max(1);
        let height = height.max(1);
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        texture
    }

    pub fn create_resource(&self, desc: &ResourceDesc) -> Result<GpuResource, GpuError> {
        if !desc.readable() && !desc.writable() {
            return Err(GpuError::UnsupportedUsage(desc.name.clone()));
        }
        match desc.kind {
            ResourceKind::Texture2D => {
                let format = parse_format(&desc.format)?;
                let usage = texture_usage(desc)?;
                let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(&desc.name),
                    size: wgpu::Extent3d {
                        width: desc.width.max(1),
                        height: desc.height.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                });
                Ok(GpuResource::Texture(texture))
            }
            ResourceKind::Buffer => {
                let usage = buffer_usage(desc)?;
                let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&desc.name),
                    size: desc.size.max(4),
                    usage,
                    mapped_at_creation: false,
                });
                Ok(GpuResource::Buffer(buffer))
            }
        }
    }

    pub fn create_resources(&self, table: &ResourceTable) -> Result<GpuResourceTable, GpuError> {
        let mut resources = HashMap::with_capacity(table.len());
        for desc in table.iter() {
            resources.insert(desc.name.clone(), self.create_resource(desc)?);
        }
        Ok(GpuResourceTable { resources })
    }

    /// 按 draw list 的实体顺序出 draw call；空列表清黑，首项 clear，后续 load。
    pub fn draw_list(&self, texture: &wgpu::Texture, list: &DrawList) -> Result<(), GpuError> {
        let pipeline = self.create_triangle_pipeline(texture.format());
        if list.items.is_empty() {
            return self.clear_texture(texture, wgpu::Color::BLACK);
        }
        for (index, item) in list.items.iter().enumerate() {
            let mesh = builtin_mesh(&item.model).unwrap_or_else(Mesh::fullscreen_triangle);
            pipeline.draw_mesh(self, texture, &mesh, item.color, index == 0)?;
        }
        Ok(())
    }

    /// 录制并提交一个只做 clear 的 render pass；用于资源 / 通道验证。
    pub fn clear_texture_rgba(
        &self,
        texture: &wgpu::Texture,
        rgba: [f64; 4],
    ) -> Result<(), GpuError> {
        self.clear_texture(
            texture,
            wgpu::Color {
                r: rgba[0],
                g: rgba[1],
                b: rgba[2],
                a: rgba[3],
            },
        )
    }

    /// 把多采样场景附件 resolve 到单采样目标。场景各 pass 都不带 resolve：
    /// 收尾统一做一次，否则每个 pass 都多一次全屏拷贝。
    pub(crate) fn resolve_scene_view(&self, view: &wgpu::TextureView, resolve: &wgpu::TextureView) {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("xgc-msaa-resolve"),
            });
        {
            let label = "xgc-msaa-resolve-pass";
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: Some(resolve),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        // resolve 是最后一次读 MSAA 内容，存了也没人再采样它。
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: self.pass_timestamps(label),
                occlusion_query_set: None,
            });
        }
        self.queue.submit(Some(encoder.finish()));
    }

    /// 清一张场景颜色附件：单采样直接 clear；多采样时 `clear_texture` 会被
    /// wgpu 拒绝（它只接受单采样纹理），改跑一个空 pass 清屏。这里不 resolve ——
    /// 场景各 pass 都不带 resolve，收尾由 `resolve_scene_view` 统一做一次。
    pub(crate) fn clear_scene_view(
        &self,
        view: &wgpu::TextureView,
        color: wgpu::Color,
    ) -> Result<(), GpuError> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("xgc-clear-scene"),
            });
        {
            let label = "xgc-clear-scene-pass";
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: self.pass_timestamps(label),
                occlusion_query_set: None,
            });
        }
        self.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// 录制并提交一个只做 clear 的 render pass；用于资源 / 通道验证。
    pub fn clear_texture(
        &self,
        texture: &wgpu::Texture,
        color: wgpu::Color,
    ) -> Result<(), GpuError> {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("xgc-clear"),
            });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("xgc-clear-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }
        self.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// 回读 RGBA8 / BGRA8 为紧凑 RGBA 字节。交换链的 sRGB 编码保持原样，避免二次转色。
    pub fn read_texture_rgba8(
        &self,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, GpuError> {
        let bgra = match texture.format() {
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
            format => {
                return Err(GpuError::Readback(format!(
                    "只支持 RGBA8 / BGRA8 线性或 sRGB 回读，实际 {format:?}"
                )))
            }
        };
        let bytes_per_row = width * 4;
        let padded_row = bytes_per_row.div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-readback"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("xgc-readback-encoder"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &buffer,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let data = self.map_readback(&buffer)?;
        let mut pixels = Vec::with_capacity((bytes_per_row * height) as usize);
        for row in 0..height {
            let start = (row * padded_row) as usize;
            pixels.extend_from_slice(&data[start..start + bytes_per_row as usize]);
        }
        drop(data);
        buffer.unmap();
        if bgra {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
        Ok(pixels)
    }

    pub(crate) fn map_readback<'a>(
        &self,
        buffer: &'a wgpu::Buffer,
    ) -> Result<wgpu::BufferView<'a>, GpuError> {
        let slice = buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device.poll(wgpu::Maintain::Wait);
        receiver
            .recv()
            .map_err(|err| GpuError::Readback(err.to_string()))?
            .map_err(|err| GpuError::Readback(err.to_string()))?;
        Ok(slice.get_mapped_range())
    }
}

pub enum GpuResource {
    Texture(wgpu::Texture),
    Buffer(wgpu::Buffer),
}

impl GpuResource {
    pub fn as_texture(&self) -> Option<&wgpu::Texture> {
        match self {
            Self::Texture(texture) => Some(texture),
            Self::Buffer(_) => None,
        }
    }

    pub fn into_texture(self) -> Option<wgpu::Texture> {
        match self {
            Self::Texture(texture) => Some(texture),
            Self::Buffer(_) => None,
        }
    }
}

pub struct GpuResourceTable {
    resources: HashMap<String, GpuResource>,
}

impl GpuResourceTable {
    pub fn get(&self, name: &str) -> Option<&GpuResource> {
        self.resources.get(name)
    }

    pub fn len(&self) -> usize {
        self.resources.len()
    }

    pub fn is_empty(&self) -> bool {
        self.resources.is_empty()
    }
}

fn parse_format(text: &str) -> Result<wgpu::TextureFormat, GpuError> {
    match text {
        "rgba8unorm" => Ok(wgpu::TextureFormat::Rgba8Unorm),
        "rgba8unorm-srgb" => Ok(wgpu::TextureFormat::Rgba8UnormSrgb),
        "rgba16float" => Ok(wgpu::TextureFormat::Rgba16Float),
        "rgba32float" => Ok(wgpu::TextureFormat::Rgba32Float),
        "bgra8unorm" => Ok(wgpu::TextureFormat::Bgra8Unorm),
        "depth32float" => Ok(wgpu::TextureFormat::Depth32Float),
        "depth24plus" => Ok(wgpu::TextureFormat::Depth24Plus),
        "r32float" => Ok(wgpu::TextureFormat::R32Float),
        other => Err(GpuError::UnsupportedFormat(other.to_string())),
    }
}

fn texture_usage(desc: &ResourceDesc) -> Result<wgpu::TextureUsages, GpuError> {
    let mut usage = wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC;
    let mut mapped = false;
    for usage_flag in &desc.usage {
        match usage_flag {
            ResourceUsage::Sampled => {
                usage |= wgpu::TextureUsages::TEXTURE_BINDING;
                mapped = true;
            }
            ResourceUsage::ColorAttachment | ResourceUsage::DepthAttachment => {
                usage |= wgpu::TextureUsages::RENDER_ATTACHMENT;
                mapped = true;
            }
            ResourceUsage::Storage => {
                usage |= wgpu::TextureUsages::STORAGE_BINDING;
                mapped = true;
            }
            ResourceUsage::Uniform => {}
        }
    }
    if mapped {
        Ok(usage)
    } else {
        Err(GpuError::UnsupportedUsage(desc.name.clone()))
    }
}

fn buffer_usage(desc: &ResourceDesc) -> Result<wgpu::BufferUsages, GpuError> {
    let mut usage = wgpu::BufferUsages::COPY_DST;
    let mut mapped = false;
    for usage_flag in &desc.usage {
        match usage_flag {
            ResourceUsage::Uniform => {
                usage |= wgpu::BufferUsages::UNIFORM;
                mapped = true;
            }
            ResourceUsage::Storage => {
                usage |= wgpu::BufferUsages::STORAGE;
                mapped = true;
            }
            ResourceUsage::Sampled
            | ResourceUsage::ColorAttachment
            | ResourceUsage::DepthAttachment => {}
        }
    }
    if mapped {
        Ok(usage)
    } else {
        Err(GpuError::UnsupportedUsage(desc.name.clone()))
    }
}
