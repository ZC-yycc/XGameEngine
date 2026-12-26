//! 实例化绘制：按网格分组，一次 draw 覆盖同模型的多个实体。

use std::borrow::Cow;
use std::collections::HashMap;

use super::assets::MeshCache;
use super::camera::Mat4;
use super::draw::{DrawItem, DrawList};
use super::frame_uniform::{create_frame_bind, create_frame_layout, FrameLighting, FrameTextures};
use super::gpu::{GpuContext, GpuError};
use super::gpu_mesh::GpuMeshCache;
use super::mesh::Mesh;
use super::pipeline::RenderCache;
use super::texture_bind::TextureBinding;

pub struct InstancedPipeline {
    pipeline: wgpu::RenderPipeline,
    normal_pipeline: wgpu::RenderPipeline,
    camera_layout: wgpu::BindGroupLayout,
    instance_layout: wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    sample_count: u32,
    /// 实例缓冲与绑定组跨帧复用（只增不减）：50k 实例每帧 4.8MB 新建 buffer/bind
    /// 是纯开销，稳态只需 `write_buffer` 覆盖。
    instance_slots: Vec<(wgpu::Buffer, wgpu::BindGroup, u64)>,
    /// 实例字节打包暂存：跨帧复用，避免每帧再分配 4.8MB。
    scratch: Vec<u8>,
    /// 单模型静态场景的实例流已经写入 GPU 后，按世界 / 选择修订复用分组和槽位，
    /// 避免每帧重新遍历 50k 项并打包 96 B 记录。
    static_key: Option<u64>,
    static_prepared: Vec<StaticPrepared>,
}

impl InstancedPipeline {
    pub(crate) fn raw(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }

    pub(crate) fn raw_with_normals(&self) -> &wgpu::RenderPipeline {
        &self.normal_pipeline
    }

    pub(crate) fn camera_layout(&self) -> &wgpu::BindGroupLayout {
        &self.camera_layout
    }
}

const INSTANCED_WGSL: &str = concat!(
    include_str!("sky_common.wgsl"),
    include_str!("scene_shading.wgsl"),
    include_str!("instanced.wgsl")
);

/// 实例槽缓冲的分配容量（字节）：按 2 的幂给后续帧留增长余量，至少容纳一个实例（96 B）。
///
/// 分配大小与复用记账必须是同一个值；否则实例数在幂次余量内增长（例如 13→16 个实例，
/// 1248 B → 1536 B，而记账容量 2048 B）时会被误判为可复用并越界写入。
fn instance_buffer_capacity(need: u64) -> u64 {
    need.next_power_of_two().max(96)
}

impl GpuContext {
    pub fn create_instanced_pipeline(
        &self,
        format: wgpu::TextureFormat,
        depth: bool,
        texture_layout: &wgpu::BindGroupLayout,
        sample_count: u32,
    ) -> InstancedPipeline {
        let shader = self
            .device()
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("xgc-instanced"),
                source: wgpu::ShaderSource::Wgsl(INSTANCED_WGSL.into()),
            });
        let camera_layout = create_frame_layout(self, "xgc-instanced-camera");
        let instance_layout =
            self.device()
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("xgc-instanced-models"),
                    entries: &[wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            // 模型矩阵 64B + 颜色 16B + 材质（metallic / roughness）16B。
                            min_binding_size: wgpu::BufferSize::new(96),
                        },
                        count: None,
                    }],
                });
        let pipeline_layout =
            self.device()
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("xgc-instanced-layout"),
                    bind_group_layouts: &[&camera_layout, &instance_layout, texture_layout],
                    push_constant_ranges: &[],
                });
        let default_constants = HashMap::new();
        let mut normal_constants = HashMap::new();
        normal_constants.insert("HAS_VERTEX_NORMALS".to_string(), 1.0);
        let create_pipeline = |label: &'static str, constants: &HashMap<String, f64>| {
            let compilation_options = || wgpu::PipelineCompilationOptions {
                constants,
                ..Default::default()
            };
            self.device()
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs"),
                        compilation_options: compilation_options(),
                        buffers: &[
                            wgpu::VertexBufferLayout {
                                array_stride: 12,
                                step_mode: wgpu::VertexStepMode::Vertex,
                                attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                            },
                            wgpu::VertexBufferLayout {
                                array_stride: 8,
                                step_mode: wgpu::VertexStepMode::Vertex,
                                attributes: &wgpu::vertex_attr_array![1 => Float32x2],
                            },
                            // 法线流：模型没导法线时缓冲里是全零（片元退回导数叉积）。
                            wgpu::VertexBufferLayout {
                                array_stride: 12,
                                step_mode: wgpu::VertexStepMode::Vertex,
                                attributes: &wgpu::vertex_attr_array![2 => Float32x3],
                            },
                            wgpu::VertexBufferLayout {
                                array_stride: 4,
                                step_mode: wgpu::VertexStepMode::Instance,
                                attributes: &wgpu::vertex_attr_array![3 => Uint32],
                            },
                        ],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: depth.then_some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: true,
                        depth_compare: wgpu::CompareFunction::Less,
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: sample_count,
                        ..Default::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs"),
                        compilation_options: compilation_options(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: Some(wgpu::BlendState::REPLACE),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview: None,
                    cache: None,
                })
        };
        let pipeline = create_pipeline("xgc-instanced-pipeline", &default_constants);
        let normal_pipeline = create_pipeline("xgc-instanced-normals-pipeline", &normal_constants);
        InstancedPipeline {
            pipeline,
            normal_pipeline,
            camera_layout,
            instance_layout,
            format,
            sample_count,
            instance_slots: Vec::new(),
            scratch: Vec::new(),
            static_key: None,
            static_prepared: Vec::new(),
        }
    }
}

struct Group<'a> {
    /// 分组键：静态组借用 draw list 里的模型路径；形变 / 蒙皮组是 `deform:实体:模型`。
    key: Cow<'a, str>,
    source: &'a str,
    pose: Option<Vec<[f32; 16]>>,
    morph_weights: Option<Vec<f32>>,
    /// 只收集顺序，写入实例缓冲时再从绘制列表读取矩阵和材质。
    instances: Vec<&'a DrawItem>,
}

struct Prepared<'a> {
    mesh_key: Cow<'a, str>,
    slot: usize,
    count: u32,
}

pub(crate) struct InstancedRequest<'a> {
    /// 场景 pass 的颜色附件；多采样时是 MSAA 视图，收尾由渲染器统一 resolve。
    pub(crate) view: &'a wgpu::TextureView,
    pub(crate) sample_count: u32,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) list: &'a DrawList,
    pub(crate) meshes: &'a mut MeshCache,
    pub(crate) gpu_meshes: &'a mut GpuMeshCache,
    pub(crate) view_proj: Mat4,
    pub(crate) lighting: FrameLighting,
    pub(crate) shadow_view: &'a wgpu::TextureView,
    pub(crate) shadow_sampler: &'a wgpu::Sampler,
    pub(crate) point_shadow_view: &'a wgpu::TextureView,
    /// 预过滤环境立方体 / BRDF 表 / 线性采样器（天空关时也绑着，着色端按开关跳过）。
    pub(crate) env_cube: &'a wgpu::TextureView,
    pub(crate) brdf_lut: &'a wgpu::TextureView,
    pub(crate) env_sampler: &'a wgpu::Sampler,
    pub(crate) depth: &'a wgpu::TextureView,
    pub(crate) clear_color: wgpu::Color,
    pub(crate) textures: &'a TextureBinding,
    /// 仅无姿态、单模型静态场景提供。键变化时必须重新写实例流。
    pub(crate) static_cache_key: Option<u64>,
    pub(crate) indices: &'a super::visibility::Indices,
}

#[derive(Clone)]
struct StaticPrepared {
    mesh_key: String,
    slot: usize,
    count: u32,
}

impl RenderCache {
    /// 按模型分组实例化绘制；返回实际 draw call 数。
    pub(crate) fn draw_list_instanced<'a>(
        &mut self,
        context: &GpuContext,
        request: &mut InstancedRequest<'a>,
    ) -> Result<usize, GpuError> {
        let view = request.view;
        let sample_count = request.sample_count;
        let format = request.format;
        let list = request.list;
        let meshes = &mut *request.meshes;
        let gpu_meshes = &mut *request.gpu_meshes;
        let view_proj = request.view_proj;
        let depth = request.depth;
        let textures = request.textures;
        if list.items.is_empty() {
            context.clear_scene_view(view, request.clear_color)?;
            return Ok(0);
        }
        if self
            .instanced
            .as_ref()
            .is_none_or(|(current, count, _)| *current != format || *count != sample_count)
        {
            self.instanced = Some((
                format,
                sample_count,
                context.create_instanced_pipeline(format, true, textures.layout(), sample_count),
            ));
        }
        let pipeline = &mut self.instanced.as_mut().unwrap().2;
        if pipeline.format != format || pipeline.sample_count != sample_count {
            return Err(GpuError::Pipeline(
                "实例化管线格式 / 采样数不一致".to_string(),
            ));
        }

        let static_hit = request.static_cache_key.is_some_and(|key| {
            pipeline.static_key == Some(key) && !pipeline.static_prepared.is_empty()
        });
        if !static_hit {
            pipeline.static_key = None;
            pipeline.static_prepared.clear();
        }

        let buckets = if static_hit {
            Vec::new()
        } else {
            let mut groups: HashMap<Cow<'a, str>, usize> = HashMap::new();
            let mut buckets: Vec<Group<'a>> = Vec::new();
            // 上一项静态分组缓存：50k 同模型场景几乎每项都命中，省掉两次 MeshCache
            // 查找、String 分配与 HashMap 哈希；分组键与首次出现顺序完全不变。
            let mut last_static: Option<(&'a str, usize)> = None;
            for item in &list.items {
                let model = item.model.as_ref();
                if item.pose.is_none() {
                    if let Some((last_model, index)) = last_static {
                        if last_model == model {
                            buckets[index].instances.push(item);
                            continue;
                        }
                    }
                }
                let (effective, reusable) = {
                    let loaded = meshes
                        .get(model)
                        .map_err(|err| GpuError::Mesh(err.to_string()))?;
                    // 同模型的下一项可能使用不同的权重，不能凭本项零位移跳过解析。
                    (
                        loaded.and_then(|mesh| super::morph::effective_weights(mesh, item)),
                        loaded.is_some_and(|mesh| mesh.morph.is_none()),
                    )
                };
                let morph_active = super::morph::has_displacement(effective.as_deref());
                let deform = item.pose.is_some() || morph_active;
                let key: Cow<'a, str> = if deform {
                    Cow::Owned(format!("deform:{}:{}", item.entity.raw(), model))
                } else {
                    Cow::Borrowed(model)
                };
                let index = match groups.entry(key) {
                    std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let group_key = entry.key().clone();
                        let index = buckets.len();
                        entry.insert(index);
                        buckets.push(Group {
                            key: group_key,
                            source: model,
                            pose: item.pose.clone(),
                            morph_weights: effective
                                .filter(|weights| super::morph::has_displacement(Some(weights))),
                            instances: if !deform && reusable && list.single_model() {
                                Vec::with_capacity(list.len())
                            } else {
                                Vec::new()
                            },
                        });
                        index
                    }
                };
                if !deform && reusable {
                    last_static = Some((model, index));
                }
                buckets[index].instances.push(item);
            }
            buckets
        };

        let camera_bind = {
            create_frame_bind(
                context,
                pipeline.camera_layout(),
                view_proj,
                &request.lighting,
                FrameTextures {
                    shadow: request.shadow_view,
                    shadow_sampler: request.shadow_sampler,
                    point_shadow: request.point_shadow_view,
                    env_cube: request.env_cube,
                    brdf_lut: request.brdf_lut,
                    env_sampler: request.env_sampler,
                },
            )
        };

        let mut prepared = if static_hit {
            pipeline
                .static_prepared
                .iter()
                .map(|cached| Prepared {
                    mesh_key: Cow::Owned(cached.mesh_key.clone()),
                    slot: cached.slot,
                    count: cached.count,
                })
                .collect()
        } else {
            Vec::with_capacity(buckets.len())
        };
        for (slot, group) in buckets.iter().enumerate() {
            {
                let loaded = meshes
                    .get(group.source)
                    .map_err(|err| GpuError::Mesh(err.to_string()))?;
                let fallback = loaded.is_none().then(Mesh::fullscreen_triangle);
                let mesh = loaded.unwrap_or_else(|| fallback.as_ref().unwrap());
                if mesh.positions.is_empty() {
                    continue;
                }
                if group.pose.is_some() || group.morph_weights.is_some() {
                    let (positions, normals) = super::morph::deform_geometry(
                        mesh,
                        group.morph_weights.as_deref(),
                        group.pose.as_deref(),
                    );
                    gpu_meshes.upload_deformed_with_normals(
                        context,
                        group.key.as_ref(),
                        mesh,
                        &positions,
                        normals.as_deref(),
                        textures,
                    );
                } else {
                    gpu_meshes.upload(context, group.key.as_ref(), mesh, request.textures);
                }
            }
            {
                let count = group.instances.len();
                // 每实例 96B 一次写进复用暂存（原先 24 次 `extend_from_slice`），
                // 然后只写缓冲不重建；槽位按分组序稳定复用。
                pipeline.scratch.clear();
                pipeline.scratch.resize(count * 96, 0);
                for (record, item) in pipeline.scratch.chunks_exact_mut(96).zip(&group.instances) {
                    let tail = [item.metallic, item.roughness, 0.0, 0.0];
                    let values = item
                        .transform
                        .iter()
                        .chain(item.color.iter())
                        .chain(tail.iter());
                    for (word, value) in record.chunks_exact_mut(4).zip(values) {
                        word.copy_from_slice(&value.to_le_bytes());
                    }
                }
                let need = pipeline.scratch.len() as u64;
                let reusable = pipeline
                    .instance_slots
                    .get(slot)
                    .is_some_and(|(_, _, capacity)| *capacity >= need);
                if reusable {
                    let (buffer, _, capacity) = &pipeline.instance_slots[slot];
                    // 容量记账必须与缓冲实际大小一致：旧实现按 `need` 建缓冲却按 2 的幂记容量，
                    // 同槽位实例数在 13→16 这类幂次余量内增长时 `write_buffer` 直接越界。
                    debug_assert!(
                        buffer.size() == *capacity && *capacity >= need,
                        "实例槽缓冲大小 {size} 与记账容量 {capacity} 不一致（本次写入 {need} B）",
                        size = buffer.size()
                    );
                    context.queue().write_buffer(buffer, 0, &pipeline.scratch);
                } else {
                    // 缓冲一次按 2 的幂分配（至少 1 个实例），之后同槽位只写不重建；
                    // 复用判据的 `capacity` 必须就是缓冲的真实字节数，不能是“预计以后会分配”的值。
                    let capacity = instance_buffer_capacity(need);
                    let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
                        label: Some("xgc-instanced-models-buffer"),
                        size: capacity,
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    context.queue().write_buffer(&buffer, 0, &pipeline.scratch);
                    let bind = context
                        .device()
                        .create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("xgc-instanced-models-bind"),
                            layout: &pipeline.instance_layout,
                            entries: &[wgpu::BindGroupEntry {
                                binding: 0,
                                resource: buffer.as_entire_binding(),
                            }],
                        });
                    let entry = (buffer, bind, capacity);
                    if slot < pipeline.instance_slots.len() {
                        pipeline.instance_slots[slot] = entry;
                    } else {
                        pipeline.instance_slots.push(entry);
                    }
                }
            }
            prepared.push(Prepared {
                mesh_key: group.key.clone(),
                slot,
                count: group.instances.len() as u32,
            });
        }
        if !static_hit {
            if let Some(key) = request.static_cache_key {
                pipeline.static_key = Some(key);
                pipeline.static_prepared = prepared
                    .iter()
                    .map(|entry| StaticPrepared {
                        mesh_key: entry.mesh_key.to_string(),
                        slot: entry.slot,
                        count: entry.count,
                    })
                    .collect();
            }
        }

        // 可见数不写入常驻分组，相机转回时仍须能取回全部实例。
        for draw in &mut prepared {
            draw.count = draw.count.min(request.indices.count);
        }
        prepared.retain(|draw| draw.count > 0);
        let mut encoder =
            context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("xgc-instanced-encoder"),
                });
        {
            let label = "xgc-instanced-pass";
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(request.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: context.pass_timestamps(label),
                occlusion_query_set: None,
            });
            for draw in &prepared {
                let Some(mesh) = gpu_meshes.get(draw.mesh_key.as_ref()) else {
                    continue;
                };
                if mesh.has_normals {
                    pass.set_pipeline(pipeline.raw_with_normals());
                } else {
                    pass.set_pipeline(pipeline.raw());
                }
                pass.set_bind_group(0, &camera_bind, &[]);
                pass.set_bind_group(1, &pipeline.instance_slots[draw.slot].1, &[]);
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_vertex_buffer(1, mesh.uv_buffer.slice(..));
                pass.set_vertex_buffer(2, mesh.normal_buffer.slice(..));
                pass.set_vertex_buffer(3, request.indices.slice());
                pass.set_bind_group(2, &mesh.texture_group, &[]);
                if let Some(indices) = &mesh.index_buffer {
                    pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.indices, 0, 0..draw.count);
                } else {
                    pass.draw(0..mesh.vertices, 0..draw.count);
                }
            }
        }
        {
            context.queue().submit(Some(encoder.finish()));
        }
        Ok(prepared.len())
    }
}

#[cfg(test)]
mod tests {
    use super::instance_buffer_capacity;

    #[test]
    fn instance_buffer_capacity_covers_power_of_two_growth() {
        // 13→16 实例（1248→1536 B）必须落在同一个 2048 B 槽位缓冲里；缓冲按容量分配，
        // 容量按同一函数记账，复用判据才与实际写入范围一致。
        assert_eq!(instance_buffer_capacity(0), 96);
        assert_eq!(instance_buffer_capacity(1), 96);
        assert_eq!(instance_buffer_capacity(96), 128);
        assert_eq!(instance_buffer_capacity(97), 128);
        assert_eq!(instance_buffer_capacity(1248), 2048);
        assert_eq!(instance_buffer_capacity(1536), 2048);
        assert_eq!(instance_buffer_capacity(2048), 2048);
        assert_eq!(instance_buffer_capacity(2049), 4096);
        for need in [96, 1248, 1536, 1920, 2048, 2049, 3072, 4800] {
            assert!(instance_buffer_capacity(need) >= need);
        }
    }
}
