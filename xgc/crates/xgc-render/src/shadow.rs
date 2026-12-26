//! 方向光阴影的 GPU 侧：深度数组（每层一个级联）+ 深度 pass 管线。
//!
//! CPU 侧的级联拟合在 `shadow_csm`（纯函数、可单测）；这里只负责资源与绘制。

use std::ops::Range;

use super::draw::DrawItem;
use super::gpu::GpuContext;
use super::gpu_mesh::GpuMeshCache;
use super::point_shadow::{PointShadow, PointShadowTarget, POINT_SHADOW_FACES};

pub use super::shadow_csm::{
    cascade_shadow_matrices, fit_directional_shadow, ShadowCascades, SHADOW_CASCADES,
    SHADOW_DEPTH_BIAS, SHADOW_RESOLUTION,
};

const SHADOW_WGSL: &str = r#"
struct ShadowFrame {
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: ShadowFrame;

struct Instance {
    model: mat4x4<f32>,
};

@group(1) @binding(0)
var<storage, read> instances: array<Instance>;

@vertex
fn vs(@location(0) position: vec3<f32>, @location(1) index: u32) -> @builtin(position) vec4<f32> {
    let world = instances[index].model * vec4<f32>(position, 1.0);
    return frame.light_view_proj * world;
}
"#;

/// 阴影 pass 与旧引擎同款：constant 2 / slope_scale 2 抵消自阴影条纹。
/// 静态与 GPU 蒙皮投射体共用这一份，否则同一表面的条纹会分成两套。
pub(super) const CASTER_DEPTH_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: 2,
    slope_scale: 2.0,
    clamp: 0.0,
};

/// 阴影帧的投影矩阵槽位。每个方向级联和点光面各占一个，设备生命周期内复用。
struct ShadowFrameSlot {
    buffer: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

/// 阴影图 + 比较采样器 + 深度 pass 管线（设备生命周期内复用）。
pub(crate) struct ShadowTarget {
    sizes: [u32; 2],
    map_view: wgpu::TextureView,
    /// 每级一个 layer 视图：深度数组的每一层单独开一次 pass。
    layer_views: [wgpu::TextureView; SHADOW_CASCADES],
    /// 没有阴影时绑定的 1×1 假图：主 pass 的绑定组布局是固定的，不能"这次不绑"。
    fallback_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
    /// GPU palette 变形的投射体（与静态那支共用同一批级联 / 立方体 pass）。
    skin: super::shadow_skin::SkinnedShadow,
    /// 点光立方体阴影的六面深度图与面视图。
    point: PointShadowTarget,
    instance_layout: wgpu::BindGroupLayout,
    static_batches: Vec<Range<u32>>,
    /// 阴影实例缓冲与绑定组跨帧复用（容量够就只 `write_buffer`）：50k 投射体每帧
    /// 3.2MB 新建 buffer/bind 是纯开销；字节打包暂存一并复用。
    instance_buffer: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    instance_bytes: Vec<u8>,
    /// 无姿态静态场景的投射体列表。模型矩阵和批次不随光视图矩阵变化，按世界
    /// revision 复用，避免每帧重扫 50k DrawItem 并重新打包 3.2 MiB。
    static_casters: Option<(u64, Vec<super::shadow_skin::Caster<'static>>)>,
    /// 每级 / 每面复用的光视图 uniform。每帧只覆写 64 字节矩阵，避免在 S1 的
    /// 十个阴影 pass 上重复创建 GPU buffer 和 bind group。
    frame_slots: [ShadowFrameSlot; SHADOW_CASCADES + POINT_SHADOW_FACES],
}

impl ShadowFrameSlot {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-shadow-frame-buffer"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("xgc-shadow-frame-bind"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self { buffer, bind }
    }
}

fn directional_views(
    device: &wgpu::Device,
    resolution: u32,
) -> (wgpu::TextureView, [wgpu::TextureView; SHADOW_CASCADES]) {
    let map = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("xgc-shadow-map"),
        size: wgpu::Extent3d {
            width: resolution,
            height: resolution,
            depth_or_array_layers: SHADOW_CASCADES as u32,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let array_desc = wgpu::TextureViewDescriptor {
        label: Some("xgc-shadow-array"),
        format: Some(wgpu::TextureFormat::Depth32Float),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        aspect: wgpu::TextureAspect::DepthOnly,
        base_mip_level: 0,
        mip_level_count: Some(1),
        base_array_layer: 0,
        array_layer_count: Some(SHADOW_CASCADES as u32),
    };
    let map_view = map.create_view(&array_desc);
    let layers = std::array::from_fn(|layer| {
        map.create_view(&wgpu::TextureViewDescriptor {
            label: Some("xgc-shadow-layer"),
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: layer as u32,
            array_layer_count: Some(1),
            ..array_desc.clone()
        })
    });
    (map_view, layers)
}

impl ShadowTarget {
    pub(crate) fn new(context: &GpuContext, sizes: [u32; 2]) -> Self {
        let [sun, point] = sizes;
        let device = context.device();
        let fallback = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("xgc-shadow-fallback"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        // 比较采样器：硬件替我们做"片元深度 vs 存图深度"的比较。
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("xgc-shadow-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            compare: Some(wgpu::CompareFunction::Less),
            ..Default::default()
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("xgc-shadow"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_WGSL.into()),
        });
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("xgc-shadow-frame"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(64),
                },
                count: None,
            }],
        });
        let instance_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("xgc-shadow-instances"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(64),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("xgc-shadow-layout"),
            bind_group_layouts: &[&frame_layout, &instance_layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("xgc-shadow-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[
                    wgpu::VertexBufferLayout {
                        array_stride: 12,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                    },
                    wgpu::VertexBufferLayout {
                        array_stride: 4,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![1 => Uint32],
                    },
                ],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: CASTER_DEPTH_BIAS,
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: None,
            multiview: None,
            cache: None,
        });
        let (map_view, layer_views) = directional_views(device, sun);
        let skin = super::shadow_skin::SkinnedShadow::new(context, &frame_layout);
        let frame_slots = std::array::from_fn(|_| ShadowFrameSlot::new(device, &frame_layout));
        Self {
            sizes,
            map_view,
            layer_views,
            fallback_view: fallback.create_view(&wgpu::TextureViewDescriptor {
                label: Some("xgc-shadow-fallback-array"),
                format: Some(wgpu::TextureFormat::Depth32Float),
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                aspect: wgpu::TextureAspect::DepthOnly,
                base_mip_level: 0,
                mip_level_count: Some(1),
                base_array_layer: 0,
                array_layer_count: Some(1),
            }),
            sampler,
            pipeline,
            skin,
            point: PointShadowTarget::new(context, point),
            instance_layout,
            static_batches: Vec::new(),
            instance_buffer: None,
            instance_bytes: Vec::new(),
            static_casters: None,
            frame_slots,
        }
    }

    pub(crate) fn sizes(&self) -> [u32; 2] {
        self.sizes
    }

    /// 换灯只需要重建改变尺寸的贴图，投射管线与蒙皮缓冲仍能复用。
    pub(crate) fn ensure_sizes(&mut self, context: &GpuContext, sizes: [u32; 2]) {
        if self.sizes[0] != sizes[0] {
            (self.map_view, self.layer_views) = directional_views(context.device(), sizes[0]);
        }
        if self.sizes[1] != sizes[1] {
            self.point = PointShadowTarget::new(context, sizes[1]);
        }
        self.sizes = sizes;
    }

    /// 更新指定阴影 pass 的矩阵并返回常驻绑定组。
    fn write_frame(
        &self,
        context: &GpuContext,
        slot: usize,
        matrix: super::camera::Mat4,
    ) -> &wgpu::BindGroup {
        let mut bytes = [0u8; 64];
        for (word, value) in bytes.chunks_exact_mut(4).zip(matrix) {
            word.copy_from_slice(&value.to_le_bytes());
        }
        let frame = &self.frame_slots[slot];
        context.queue().write_buffer(&frame.buffer, 0, &bytes);
        &frame.bind
    }

    /// 主 pass 采样用：`(深度图视图, 比较采样器)`；没有阴影时用 1×1 假图。
    pub(crate) fn sample_source(&self, enabled: bool) -> (&wgpu::TextureView, &wgpu::Sampler) {
        let view = if enabled {
            &self.map_view
        } else {
            &self.fallback_view
        };
        (view, &self.sampler)
    }

    /// 点光立方体阴影的采样源；关着时给 1×1 假图（着色器按 `params.z` 整段跳过）。
    pub(crate) fn point_shadow_source(&self, enabled: bool) -> &wgpu::TextureView {
        self.point.source(enabled)
    }

    /// 把 draw list 画进阴影图：方向光每级一个 pass，点光六面各一个 pass。
    ///
    /// 静态网格与蒙皮网格都要投射；蒙皮那支走 `shadow_skin` 的 palette 管线，palette /
    /// model 并进常驻竞技场（每个 pass 只换 dynamic offset）。两种阴影共用同一份
    /// casters 与同一张实例缓冲：旧端也是「同一支 shadow pipeline，按光视图投影换
    /// 段」，分开统计会让同一投射体上传两遍。
    pub(crate) fn render(
        &mut self,
        context: &GpuContext,
        cascades: Option<&ShadowCascades>,
        point: Option<&PointShadow>,
        items: &[DrawItem],
        sources: &mut super::shadow_skin::CasterSources<'_>,
        static_cache_key: Option<u64>,
    ) -> Result<ShadowStats, String> {
        let directional_passes = cascades
            .filter(|cascades| cascades.count > 0)
            .map(|cascades| cascades.count.min(SHADOW_CASCADES))
            .unwrap_or(0);
        if items.is_empty() || (directional_passes == 0 && point.is_none()) {
            return Ok(ShadowStats::default());
        }
        let cache_hit = static_cache_key.is_some_and(|key| {
            self.static_casters
                .as_ref()
                .is_some_and(|(cached, _)| *cached == key)
        });
        let cached_casters = cache_hit.then(|| self.static_casters.take().unwrap().1);
        let fresh_casters;
        let casters = if cache_hit {
            cached_casters.as_ref().unwrap()
        } else {
            fresh_casters = super::shadow_skin::prepare(context, items, sources)?;
            &fresh_casters
        };
        if casters.is_empty() {
            if let (Some(key), Some(casters)) = (static_cache_key, cached_casters) {
                self.static_casters = Some((key, casters));
            }
            return Ok(ShadowStats::default());
        }
        if !cache_hit {
            batch_static_casters(casters, &mut self.static_batches);
            if let Some(key) = static_cache_key {
                if casters.iter().all(|caster| !caster.skins_here()) {
                    let owned = casters
                        .iter()
                        .map(|caster| super::shadow_skin::Caster {
                            mesh_key: std::borrow::Cow::Owned(caster.mesh_key.to_string()),
                            model: caster.model,
                            palette: None,
                        })
                        .collect();
                    self.static_casters = Some((key, owned));
                } else {
                    self.static_casters = None;
                }
            } else {
                self.static_casters = None;
            }
        }
        // 蒙皮绑定每帧只传一次、只建一次（全部级联与六个面复用），不在 pass 里重建。
        let (skin_bindings, skin_uniform_buffers) = { self.skin.bindings(context, casters) };
        let skin_meshes = &*sources.skin_meshes;
        let gpu_meshes = &*sources.gpu_meshes;
        let device = context.device();
        {
            let count = casters.len();
            if !cache_hit {
                self.instance_bytes.clear();
                self.instance_bytes.resize(count * 64, 0);
                for (record, caster) in self.instance_bytes.chunks_exact_mut(64).zip(casters) {
                    for (word, value) in record.chunks_exact_mut(4).zip(caster.model.iter()) {
                        word.copy_from_slice(&value.to_le_bytes());
                    }
                }
            }
            let need = self.instance_bytes.len() as u64;
            let reusable = self
                .instance_buffer
                .as_ref()
                .is_some_and(|(buffer, _)| buffer.size() >= need);
            if cache_hit {
                // 静态投射体的实例数据与绑定组已经由首帧写入，光视图只换 uniform。
            } else if reusable {
                let (buffer, _) = self.instance_buffer.as_ref().unwrap();
                context
                    .queue()
                    .write_buffer(buffer, 0, &self.instance_bytes);
            } else {
                // 扩容余量必须实际分配；复用只比较真实 buffer.size()，避免记账容量大于缓冲。
                let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some("xgc-shadow-instances"),
                    size: need.next_power_of_two().max(64),
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                context
                    .queue()
                    .write_buffer(&buffer, 0, &self.instance_bytes);
                let bind = context
                    .device()
                    .create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("xgc-shadow-instances-bind"),
                        layout: &self.instance_layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: buffer.as_entire_binding(),
                        }],
                    });
                self.instance_buffer = Some((buffer, bind));
            }
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("xgc-shadow-encoder"),
        });
        let mut directional_draw_calls = 0;
        for cascade in 0..directional_passes {
            let frame_bind =
                self.write_frame(context, cascade, cascades.unwrap().view_proj[cascade]);
            {
                let label = "xgc-shadow-pass";
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.layer_views[cascade],
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: context.pass_timestamps(label),
                    occlusion_query_set: None,
                });
                directional_draw_calls += self.draw_casters(
                    &mut pass,
                    frame_bind,
                    casters,
                    sources.visibility.shadow(Some(cascade)),
                    gpu_meshes,
                );
                directional_draw_calls +=
                    self.skin
                        .draw(&mut pass, frame_bind, &skin_bindings, skin_meshes);
            }
        }
        let mut point_draw_calls = 0usize;
        if let Some(point) = point {
            for face in 0..POINT_SHADOW_FACES {
                let frame_bind =
                    self.write_frame(context, SHADOW_CASCADES + face, point.matrices()[face]);
                {
                    let label = "xgc-point-shadow-pass";
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some(label),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: self.point.face(face),
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: context.pass_timestamps(label),
                        occlusion_query_set: None,
                    });
                    self.draw_casters(
                        &mut pass,
                        frame_bind,
                        casters,
                        sources.visibility.shadow(None),
                        gpu_meshes,
                    );
                    self.skin
                        .draw(&mut pass, frame_bind, &skin_bindings, skin_meshes);
                    // 每个面都画一遍全部投射体：这就是"逐面剔除还没做"的可观测口径。
                    point_draw_calls += casters.len();
                }
            }
        }
        {
            context.queue().submit(Some(encoder.finish()));
        }
        if let (Some(key), Some(casters)) = (static_cache_key, cached_casters) {
            self.static_casters = Some((key, casters));
        }
        Ok(ShadowStats {
            skin_uniform_buffers,
            directional_passes,
            directional_draw_calls,
            point_draw_calls,
        })
    }
    fn draw_casters(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame_bind: &wgpu::BindGroup,
        casters: &[super::shadow_skin::Caster<'_>],
        indices: &super::visibility::Indices,
        gpu_meshes: &GpuMeshCache,
    ) -> usize {
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(1, indices.slice());
        pass.set_bind_group(0, frame_bind, &[]);
        pass.set_bind_group(1, &self.instance_buffer.as_ref().unwrap().1, &[]);
        let mut draw_calls = 0;
        for slots in &self.static_batches {
            let slots = slots.start..slots.end.min(indices.count);
            if slots.is_empty() {
                continue;
            }
            let caster = &casters[slots.start as usize];
            let Some(gpu) = gpu_meshes.get(caster.mesh_key.as_ref()) else {
                continue;
            };
            pass.set_vertex_buffer(0, gpu.vertex_buffer.slice(..));
            if let Some(indices) = &gpu.index_buffer {
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..gpu.indices, 0, slots);
            } else {
                pass.draw(0..gpu.vertices, slots);
            }
            draw_calls += 1;
        }
        draw_calls
    }
}

/// 一帧实际执行的方向光阴影阶段与提交数、点光逐面投射体数和蒙皮缓冲分配数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ShadowStats {
    pub(crate) skin_uniform_buffers: usize,
    pub(crate) directional_passes: usize,
    pub(crate) directional_draw_calls: usize,
    pub(crate) point_draw_calls: usize,
}

/// 只合并同网格的连续槽位。实例流中的槽号仍查原顺序的模型矩阵，
/// CPU 蒙皮按实体区分网格，GPU 蒙皮由另一条管线绘制并保留自己的槽位。
fn batch_static_casters(casters: &[super::shadow_skin::Caster<'_>], batches: &mut Vec<Range<u32>>) {
    batches.clear();
    let mut start = 0;
    for group in
        casters.chunk_by(|a, b| a.skins_here() == b.skins_here() && a.mesh_key == b.mesh_key)
    {
        let end = start + group.len() as u32;
        if !group[0].skins_here() {
            batches.push(start..end);
        }
        start = end;
    }
}

#[cfg(test)]
mod tests {
    use super::fit_directional_shadow;
    use crate::shot::Bounds;
    use crate::transform_point;

    fn project(matrix: crate::Mat4, point: [f32; 3]) -> [f32; 3] {
        let [x, y, z, w] = transform_point(matrix, [point[0], point[1], point[2], 1.0]);
        [x / w, y / w, z / w]
    }

    #[test]
    fn empty_bounds_have_no_shadow_fit() {
        assert!(fit_directional_shadow([0.0, -1.0, 0.0], &Bounds::EMPTY).is_none());
    }

    #[test]
    fn fit_covers_the_whole_scene() {
        let bounds = Bounds {
            min: [-12.0, -1.0, -12.0],
            max: [12.0, 9.0, 12.0],
        };
        let matrix = fit_directional_shadow([0.45, -1.0, 0.35], &bounds).unwrap();
        for corner in bounds.corners() {
            let [x, y, z] = project(matrix, corner);
            assert!(
                x.abs() <= 1.0 && y.abs() <= 1.0 && (0.0..=1.0).contains(&z),
                "角点 {corner:?} 落在阴影视锥外：{x} {y} {z}"
            );
        }
    }

    #[test]
    fn shadow_depth_orders_by_distance_to_the_light() {
        let bounds = Bounds {
            min: [-5.0, -5.0, -5.0],
            max: [5.0, 5.0, 5.0],
        };
        let matrix = fit_directional_shadow([0.0, -1.0, 0.0], &bounds).unwrap();
        let top = project(matrix, [0.0, 5.0, 0.0])[2];
        let bottom = project(matrix, [0.0, -5.0, 0.0])[2];
        assert!(
            top < bottom,
            "离光源更近的点深度必须更小：{top} vs {bottom}"
        );
    }

    #[test]
    fn zero_direction_degrades_to_straight_down() {
        let bounds = Bounds {
            min: [-1.0; 3],
            max: [1.0; 3],
        };
        let matrix = fit_directional_shadow([0.0, 0.0, 0.0], &bounds).unwrap();
        let top = project(matrix, [0.0, 1.0, 0.0])[2];
        let bottom = project(matrix, [0.0, -1.0, 0.0])[2];
        assert!(top < bottom, "零方向退化成垂直向下：{top} vs {bottom}");
    }
}
