//! 指定游戏帧的刚体与阴影诊断。正常绘制不创建探针资源，不改变附件用途。

use super::{GpuContext, GpuError, RenderStats, Renderer, World};
use xgc_asset::localization::GameText;

/// 同一帧的 CPU 上传输入和设备采样结果。均为小端字节，主通道按模型分组。
pub struct RigidFrameProbe {
    /// 含游戏视图、光照及四级阴影矩阵，沿用主绘制的 uniform 编码。
    pub frame: Vec<u8>,
    /// 每组连续的平移段和基向量材质段。
    pub instances: Vec<u8>,
    /// 逐投射体 4×4 模型矩阵，按阴影批次顺序。
    pub casters: Vec<u8>,
    /// 各级联连续的正方形 Depth32Float 图层。
    pub shadow_size: u32,
    pub depth: Vec<u8>,
    /// 场景颜色附件的采样结果，按目标宽高逐行排列的 RGBA16Float。
    pub hdr: Vec<u8>,
}

impl Renderer {
    /// 同步读取最近一次成功绘制的场景颜色附件，不含 HUD、曝光和显示转换。
    /// 诊断视图同样可用，每像素按 RGBA 顺序返回四个小端半精度数。
    pub fn read_scene_hdr(&self, context: &GpuContext) -> Result<Vec<u8>, GpuError> {
        let missing = || GpuError::Readback("尚无可读取的场景颜色附件".into());
        let scene = self
            .targets
            .hdr
            .as_ref()
            .and_then(super::hdr::HdrStage::scene_source)
            .ok_or_else(missing)?;
        let shadow = self.shadow.as_ref().ok_or_else(missing)?;
        // 单独读颜色时不绑定或读取任何深度层。
        let (_, hdr) = read_planes(context, shadow, false, scene)?;
        Ok(hdr)
    }

    /// 走正常游戏绘制，在返回前同步采样一次。只用于有完整方向光级联的分组刚体诊断。
    /// 此帧包含读回和管线创建，不能纳入计时。
    pub fn probe_rigid_game(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        text: &GameText,
    ) -> Result<(RenderStats, RigidFrameProbe), GpuError> {
        self.markers.probe_frame = Some(Vec::new());
        let result = self.render_game(context, target, world, text);
        let frame = self.markers.probe_frame.take().unwrap();
        let stats = result?;
        let invalid = || GpuError::Readback("需要完整分组刚体、四级方向光阴影和 HDR 场景".into());
        let cache = self.static_draw_cache.as_ref().ok_or_else(invalid)?;
        let shadow = self.shadow.as_ref().ok_or_else(invalid)?;
        let scene = self
            .targets
            .hdr
            .as_ref()
            .and_then(super::hdr::HdrStage::scene_source)
            .ok_or_else(invalid)?;
        let casters = shadow.caster_bytes();
        let instances = cache.current_instances().ok_or_else(invalid)?;
        if stats.directional_shadow_passes != crate::shadow::SHADOW_CASCADES
            || cache.models.rigid.is_none()
            || frame.is_empty()
            || casters.len() != cache.list.len() * 64
            || scene.width() != target.width()
            || scene.height() != target.height()
        {
            return Err(invalid());
        }
        let shadow_size = shadow.sizes()[0];
        let (depth, hdr) = read_planes(context, shadow, true, scene)?;
        Ok((
            stats,
            RigidFrameProbe {
                frame,
                instances: instances.to_vec(),
                casters: casters.to_vec(),
                shadow_size,
                depth,
                hdr,
            },
        ))
    }
}

fn read_planes(
    context: &GpuContext,
    target: &crate::shadow::ShadowTarget,
    include_depth: bool,
    scene: &wgpu::Texture,
) -> Result<(Vec<u8>, Vec<u8>), GpuError> {
    let device = context.device();
    let resolution = if include_depth { target.sizes()[0] } else { 0 };
    let depth_size = u64::from(resolution).pow(2) * 4;
    let color_size = 8 * u64::from(scene.width()) * u64::from(scene.height());
    // 4096² 的四级深度合计 256 MiB。按层复用两份缓冲，不要求单个绑定容纳全部输出。
    let size = depth_size.max(color_size);
    let limits = device.limits();
    if size > u64::from(limits.max_storage_buffer_binding_size)
        || size > limits.max_buffer_size
        || limits.max_storage_buffers_per_shader_stage == 0
        || limits.max_compute_workgroup_size_x < 8
        || limits.max_compute_workgroup_size_y < 8
        || limits.max_compute_invocations_per_workgroup < 64
        || resolution
            .max(scene.width())
            .max(scene.height())
            .div_ceil(8)
            > limits.max_compute_workgroups_per_dimension
    {
        return Err(GpuError::Readback(
            "设备不支持本次诊断所需的计算规模或单层缓冲区".into(),
        ));
    }
    let label = Some("xgc-rigid-frame-probe");
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(include_str!("replay.wgsl").into()),
    });
    let pipeline = |entry| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label,
            layout: None,
            module: &shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let data = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let staging = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let read = |pipeline: &wgpu::ComputePipeline,
                binding,
                view: &wgpu::TextureView,
                width: u32,
                height: u32,
                bytes: u64,
                result: &mut Vec<u8>|
     -> Result<(), GpuError> {
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: data.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label,
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&data, 0, &staging, 0, bytes);
        context.queue().submit([encoder.finish()]);
        // 每次只追加本层的有效字节，释放映射后再复用暂存。
        result.extend_from_slice(&context.map_readback(&staging)?[..bytes as usize]);
        staging.unmap();
        Ok(())
    };
    let mut depth = Vec::with_capacity(depth_size as usize * crate::shadow::SHADOW_CASCADES);
    if include_depth {
        let depth_pipeline = pipeline("read_depth");
        for layer in target.directional_layers() {
            read(
                &depth_pipeline,
                0,
                layer,
                resolution,
                resolution,
                depth_size,
                &mut depth,
            )?;
        }
    }
    let mut hdr = Vec::with_capacity(color_size as usize);
    let color = scene.create_view(&Default::default());
    read(
        &pipeline("read_hdr"),
        1,
        &color,
        scene.width(),
        scene.height(),
        color_size,
        &mut hdr,
    )?;
    Ok((depth, hdr))
}
