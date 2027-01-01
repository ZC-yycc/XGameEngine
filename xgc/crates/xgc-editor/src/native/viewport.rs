//! 每个视口只创建一份可被场景写入、被界面采样的 sRGB 纹理。
use xgc_render::{GpuContext, GpuResource, ResourceDesc, ResourceUsage};
use xgc_ui::draw::{DrawList, Image, PaintStats, Painter};

/// 两个相机共用项目资源和画质设置，渲染目标独立。
pub fn viewport_renderer(state: &crate::EditorState, gpu: &GpuContext) -> xgc_render::Renderer {
    let mut renderer =
        xgc_render::Renderer::new(xgc_render::MeshCache::with_assets(state.asset_paths()));
    if let Some(project) = &state.project {
        let manifest = project.manifest();
        renderer.apply_project_settings(gpu, manifest.render, manifest.quality);
    }
    renderer
}

pub struct Viewport {
    target: GpuResource,
    image: Image,
}

fn check_size(gpu: &GpuContext, size: [u32; 2]) -> Result<(), String> {
    let max = gpu.device().limits().max_texture_dimension_2d;
    if size.iter().any(|v| *v == 0 || *v > max) {
        return Err(format!(
            "Use a viewport between 1 and {max} pixels per side."
        ));
    }
    Ok(())
}

impl Viewport {
    pub fn new(gpu: &GpuContext, painter: &Painter, size: [u32; 2]) -> Result<Self, String> {
        check_size(gpu, size)?;
        let target = gpu
            .create_resource(&ResourceDesc::texture2d(
                "editor-view",
                "rgba8unorm-srgb",
                size[0],
                size[1],
                vec![ResourceUsage::ColorAttachment, ResourceUsage::Sampled],
            ))
            .map_err(|e| e.to_string())?;
        let image = painter.bind(
            gpu.device(),
            target
                .as_texture()
                .ok_or("Could not create the viewport image.")?,
        )?;
        Ok(Self { target, image })
    }

    /// 只有创建和绑定都成功才替换，未改变的视口保留内容。
    pub fn resize(
        &mut self,
        gpu: &GpuContext,
        painter: &Painter,
        size: [u32; 2],
    ) -> Result<bool, String> {
        if self.size() == size {
            return Ok(false);
        }
        *self = Self::new(gpu, painter, size)?;
        Ok(true)
    }

    pub fn size(&self) -> [u32; 2] {
        [self.texture().width(), self.texture().height()]
    }
    pub fn target(&self) -> &GpuResource {
        &self.target
    }
    pub fn texture(&self) -> &wgpu::Texture {
        self.target.as_texture().expect("构造时已验证纹理类型")
    }
    pub fn image(&self) -> &Image {
        &self.image
    }
}

/// 显式截图才创建可读回目标。调用同一合成管线，返回紧密排列的 sRGB RGBA 字节。
pub fn capture(
    gpu: &GpuContext,
    painter: &mut Painter,
    list: &DrawList<'_>,
) -> Result<(Vec<u8>, PaintStats), String> {
    let [width, height] = list.size();
    check_size(gpu, list.size())?;
    let device = gpu.device();
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("editor-capture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let stats = painter.encode(device, &mut encoder, &output, list)?;
    gpu.queue().submit([encoder.finish()]);
    let rgba = gpu
        .read_texture_rgba8(&output, width, height)
        .map_err(|e| e.to_string())?;
    Ok((rgba, stats))
}
