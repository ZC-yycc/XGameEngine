//! HDR 场景中间目标、光晕合成与最终全屏 tone-map。
//!
//! 几何、天空与粒子先在线性 `Rgba16Float` 中合成；场景结束时按需跑一遍光晕链，
//! 再由唯一一趟 ACES pass 把「场景 + 光晕」写进显示目标（开着 FXAA 时先写 LDR
//! scratch，见 `fxaa.rs`）。UI 由调用方随后直接画到显示目标，因此不会被场景曝光、
//! 曲线或抗锯齿改变。

use std::sync::Arc;

use crate::bloom::{BLOOM_LEVELS, BLOOM_WEIGHTS};
use crate::gpu::GpuContext;
use crate::{BloomSettings, FxaaSettings, ToneMapMode};

const TONE_MAP_WGSL: &str = include_str!("../tone_map.wgsl");
pub(super) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// 曝光、光晕强度、三级权重和曲线开关，与 `ToneParams` 的 32 字节布局一致。
const TONE_PARAMS_BYTES: usize = 32;

struct HdrTarget {
    width: u32,
    height: u32,
    texture: Arc<wgpu::Texture>,
    /// 多采样附件：采样数 > 1 时场景各 pass 画进它，收尾再 resolve 到 `texture`。
    /// 采样数为 1 时不建（`None`），走的还是切片前那条单采样路径。
    msaa: Option<Arc<wgpu::Texture>>,
}

/// 场景 pass 的颜色附件：多采样时 `view` 是 MSAA 纹理、`resolve` 指向单采样
/// 的 HDR 纹理；采样数为 1 时 `view` 就是 HDR 纹理本身、`resolve` 为 `None`。
pub(super) struct SceneViews {
    pub(super) view: wgpu::TextureView,
    pub(super) resolve: Option<wgpu::TextureView>,
    pub(super) sample_count: u32,
}

/// tone-map 的画面旋钮：曝光与光晕一起传（打包后 `present` 的参数表才不过长）。
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub(super) bloom: BloomSettings,
    pub(super) exposure: f32,
    pub(super) tone_map: ToneMapMode,
}

pub(super) struct HdrStage {
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    tone_params: wgpu::Buffer,
    /// 按位比较曝光、光晕与曲线配置，避免重复写缓冲。
    tone_params_written: Option<[u32; 6]>,
    target: Option<HdrTarget>,
    pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl HdrStage {
    pub(super) fn scene_source(&self) -> Option<&wgpu::Texture> {
        self.target.as_ref().map(|target| target.texture.as_ref())
    }

    pub(super) fn new(context: &GpuContext) -> Self {
        let texture_layout =
            context
                .device()
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("xgc-hdr-texture-layout"),
                    entries: &[
                        // 场景按像素 textureLoad，逐位取原值。
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        // 光晕三级纹理比场景小，合成为把半分辨率放大回去要走采样器。
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 3,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 4,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 5,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                    ],
                });
        let sampler = context.device().create_sampler(&wgpu::SamplerDescriptor {
            label: Some("xgc-tone-map-glow-sampler"),
            // 三级光晕尺寸各差一倍，放大回全分辨率必须双线性；边界夹住即可。
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let tone_params = context.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-tone-map-tone-params"),
            size: TONE_PARAMS_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            texture_layout,
            sampler,
            tone_params,
            tone_params_written: None,
            target: None,
            pipeline: None,
        }
    }

    /// 返回与显示目标同尺寸的线性 HDR 纹理；尺寸不变时跨帧复用。
    pub(super) fn scene_texture(
        &mut self,
        context: &GpuContext,
        width: u32,
        height: u32,
    ) -> Arc<wgpu::Texture> {
        let width = width.max(1);
        let height = height.max(1);
        if self
            .target
            .as_ref()
            .is_none_or(|target| target.width != width || target.height != height)
        {
            let texture = Arc::new(context.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("xgc-hdr-scene"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }));
            self.target = Some(HdrTarget {
                width,
                height,
                texture,
                msaa: None,
            });
        }
        Arc::clone(&self.target.as_ref().unwrap().texture)
    }

    /// 场景 pass 的颜色附件。尺寸 / 采样数不变时 MSAA 纹理跨帧复用；视图每帧
    /// 现建（视图只是轻量句柄，纹理才是重资源）。
    pub(super) fn scene_views(&mut self, context: &GpuContext, sample_count: u32) -> SceneViews {
        let target = self.target.as_ref().expect("场景纹理必须先按尺寸建好");
        let (width, height) = (target.width, target.height);
        let needs_msaa = sample_count > 1;
        if needs_msaa
            && self.target.as_ref().is_some_and(|target| {
                target
                    .msaa
                    .as_ref()
                    .is_none_or(|msaa| msaa.sample_count() != sample_count)
            })
        {
            let msaa = context.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("xgc-hdr-scene-msaa"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.target.as_mut().unwrap().msaa = Some(Arc::new(msaa));
        }
        // 换回 1× 时必须把多采样目标丢掉：留着它会让场景 pass 绑上 4× 的颜色附件，
        // 而深度已经按 1× 重建——两边采样数不一致，wgpu 会直接拒绝这一趟。
        if sample_count <= 1 {
            if let Some(target) = self.target.as_mut() {
                target.msaa = None;
            }
        }
        let target = self.target.as_ref().unwrap();
        let (view, resolve) = match &target.msaa {
            Some(msaa) => (
                msaa.create_view(&wgpu::TextureViewDescriptor::default()),
                Some(
                    target
                        .texture
                        .create_view(&wgpu::TextureViewDescriptor::default()),
                ),
            ),
            None => (
                target
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default()),
                None,
            ),
        };
        SceneViews {
            view,
            resolve,
            sample_count,
        }
    }

    /// 把线性 HDR 场景（可选叠加光晕）一次性映射到 `destination`；目标的 sRGB
    /// 格式负责最终传输编码。FXAA 开着时 `destination` 是 LDR scratch 的视图，
    /// 关着时就是显示目标 —— 两边的 `format` 必须一致（`fxaa.rs` 按它分支）。
    pub(super) fn present(
        &mut self,
        context: &GpuContext,
        destination: &wgpu::TextureView,
        scene: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        look: Look,
        glow: Option<[&wgpu::TextureView; BLOOM_LEVELS]>,
    ) {
        let Look {
            bloom,
            exposure,
            tone_map,
        } = look;
        self.ensure_pipeline(context, format);
        let pipeline = &self.pipeline.as_ref().unwrap().1;
        let bits = [
            exposure.to_bits(),
            bloom.intensity.to_bits(),
            BLOOM_WEIGHTS[0].to_bits(),
            BLOOM_WEIGHTS[1].to_bits(),
            BLOOM_WEIGHTS[2].to_bits(),
            u32::from(tone_map == ToneMapMode::Off),
        ];
        if self.tone_params_written != Some(bits) {
            let mut bytes = [0u8; TONE_PARAMS_BYTES];
            for (slot, value) in bits.iter().enumerate() {
                bytes[slot * 4..slot * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }
            context.queue().write_buffer(&self.tone_params, 0, &bytes);
            self.tone_params_written = Some(bits);
        }
        // tone-map 的输入可能是 HDR 场景，也可能是 TAA 解析后的纹理：调用方传入视图，
        // 本阶段不再自己持有场景视图。绑定组每帧重建 —— 输入视图与光晕链各有独立的
        // 重建判据，跨帧缓存要维护多重失效条件，收益抵不上一次绑定创建。
        // 光晕关闭时三级输入全指向场景占位、强度恒 0，着色器整段分支跳过。
        let placeholder = [scene; BLOOM_LEVELS];
        let glow = glow.unwrap_or(placeholder);
        let bind = create_bind(
            context,
            &self.texture_layout,
            &self.sampler,
            &self.tone_params,
            scene,
            glow,
        );
        let mut encoder =
            context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("xgc-tone-map-encoder"),
                });
        {
            let label = "xgc-tone-map-pass";
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: destination,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: context.pass_timestamps(label),
                occlusion_query_set: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        context.submit_pass("tone_map", encoder.finish());
    }

    pub(super) fn ensure_pipeline(&mut self, context: &GpuContext, format: wgpu::TextureFormat) {
        if self
            .pipeline
            .as_ref()
            .is_none_or(|(current, _)| *current != format)
        {
            self.pipeline = Some((format, self.create_pipeline(context, format)));
        }
    }

    fn create_pipeline(
        &self,
        context: &GpuContext,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let shader = context
            .device()
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("xgc-tone-map"),
                source: wgpu::ShaderSource::Wgsl(TONE_MAP_WGSL.into()),
            });
        let layout = context
            .device()
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("xgc-tone-map-layout"),
                bind_group_layouts: &[&self.texture_layout],
                push_constant_ranges: &[],
            });
        context
            .device()
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("xgc-tone-map-pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview: None,
                cache: None,
            })
    }
}

/// tone-map 的 6 项绑定：场景（`textureLoad`）、光晕采样器、参数、三级光晕。
fn create_bind(
    context: &GpuContext,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    params: &wgpu::Buffer,
    scene: &wgpu::TextureView,
    glow: [&wgpu::TextureView; BLOOM_LEVELS],
) -> wgpu::BindGroup {
    context
        .device()
        .create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("xgc-hdr-texture-bind"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(scene),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(glow[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(glow[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(glow[2]),
                },
            ],
        })
}

impl super::Renderer {
    pub(super) fn hdr_scene_texture(
        &mut self,
        context: &GpuContext,
        width: u32,
        height: u32,
    ) -> Arc<wgpu::Texture> {
        self.targets
            .hdr
            .get_or_insert_with(|| HdrStage::new(context))
            .scene_texture(context, width, height)
    }

    /// 场景各 pass 的颜色附件（多采样时为 MSAA 纹理 + resolve 目标）。
    pub(super) fn hdr_scene_views(
        &mut self,
        context: &GpuContext,
        sample_count: u32,
    ) -> SceneViews {
        self.targets
            .hdr
            .get_or_insert_with(|| HdrStage::new(context))
            .scene_views(context, sample_count)
    }

    /// 场景收尾：按需跑光晕链，再把「场景 + 光晕」tone-map 到显示目标；
    /// 开着 FXAA 时 tone-map 先落 LDR scratch，再由 FXAA 平滑到显示目标。
    pub(super) fn present_scene(
        &mut self,
        context: &GpuContext,
        output: &wgpu::Texture,
        scene: &Arc<wgpu::Texture>,
        stats: &mut super::RenderStats,
        shading: super::SceneShading,
    ) {
        let diagnostic = shading != super::SceneShading::Lit;
        let bloom = if diagnostic {
            BloomSettings::default()
        } else {
            self.bloom
        };
        let exposure = if diagnostic { 1.0 } else { self.exposure };
        if bloom.is_enabled() {
            let stage = self
                .targets
                .bloom_stage
                .get_or_insert_with(|| crate::bloom::BloomStage::new(context));
            stats.passes += stage.render(context, scene, bloom, exposure);
        } else if let Some(stage) = self.targets.bloom_stage.as_mut() {
            // 当 `intensity == 0` 时释放整条链，避免占用显存，
            // 也避免把上一轮的残留视图绑进 tone-map。
            stage.release();
        }
        // 关着时链已被释放（`views()` 回 `None`），这里退化成绑场景纹理占位：
        // 强度写 0，着色器整段分支跳过，绑什么都不会被采样。
        let glow = self
            .targets
            .bloom_stage
            .as_ref()
            .and_then(|stage| stage.views());
        let scene_view = scene.create_view(&wgpu::TextureViewDescriptor::default());
        let format = output.format();
        // 开启 TAA 时关闭 FXAA，显示空间只保留一种抗锯齿。
        let fxaa = if diagnostic || self.taa.enabled {
            FxaaSettings::default()
        } else {
            self.fxaa
        };
        // FXAA 开着：tone-map 写 LDR scratch，再由 FXAA 平滑到显示目标。
        // 关着：tone-map 直接写显示目标，scratch 整份丢掉（不养显存）。
        let (tone_view, tone_source) = if fxaa.is_enabled() {
            let stage = self
                .targets
                .fxaa_stage
                .get_or_insert_with(|| crate::fxaa::FxaaStage::new(context));
            // 暂存按**显示目标**的尺寸与格式建：FXAA 是显示空间的后处理，
            // 场景纹理尺寸只是当前实现里恰好等于输出尺寸，别把两者绑死。
            let texture = stage.scratch(context, output.width(), output.height(), format);
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (view, Some(texture))
        } else {
            if let Some(stage) = self.targets.fxaa_stage.as_mut() {
                stage.release();
            }
            (
                output.create_view(&wgpu::TextureViewDescriptor::default()),
                None,
            )
        };
        self.targets
            .hdr
            .as_mut()
            .expect("HDR 目标必须先完成场景渲染")
            .present(
                context,
                &tone_view,
                &scene_view,
                format,
                Look {
                    bloom,
                    exposure,
                    tone_map: if diagnostic {
                        ToneMapMode::Off
                    } else {
                        self.tone_map
                    },
                },
                glow,
            );
        stats.passes += 1;
        if let Some(source) = tone_source {
            let target = output.create_view(&wgpu::TextureViewDescriptor::default());
            let stage = self.targets.fxaa_stage.as_mut().expect("刚建过 FXAA 阶段");
            stats.passes += stage.present(context, &source, &target, format);
        }
    }
}

#[cfg(test)]
impl super::Renderer {
    /// 测试检查关闭光晕后中间链是否完整释放。
    pub(crate) fn bloom_chain_size(&self) -> Option<(u32, u32)> {
        self.targets
            .bloom_stage
            .as_ref()
            .and_then(|stage| stage.chain_size())
    }
}

#[cfg(test)]
mod transfer;

#[cfg(test)]
mod tests {
    use xgc_world::World;

    use crate::assets::MeshCache;
    use crate::gpu::{GpuContext, GpuResource};
    use crate::resources::{ResourceDesc, ResourceUsage};
    use crate::BloomSettings;
    use crate::Renderer;

    /// 集成用例只能看像素：关掉光晕后画面照样对，但链留着白占显存。
    /// 显存侧没有外部可观测口径，所以在 crate 内直接看链还在不在。
    #[test]
    fn turning_bloom_off_releases_the_chain() {
        let Ok(context) = GpuContext::headless() else {
            eprintln!("skip: 没有可用 GPU 适配器");
            return;
        };
        let desc = ResourceDesc::texture2d(
            "hdr-chain-target",
            "rgba8unorm",
            8,
            8,
            vec![ResourceUsage::ColorAttachment],
        );
        let GpuResource::Texture(texture) = context.create_resource(&desc).unwrap() else {
            panic!("渲染目标不是纹理");
        };
        let world = World::new();
        let mut renderer = Renderer::new(MeshCache::new("."));
        renderer.set_clear_color([1.4, 1.4, 1.4, 1.0]);
        renderer.set_bloom(BloomSettings {
            intensity: 1.0,
            ..BloomSettings::default()
        });

        let stats = renderer.render(&context, &texture, &world).unwrap();
        assert!(
            stats.passes == 11,
            "开着光晕应是场景 + 9 段链 + tone-map：{}",
            stats.passes
        );
        assert!(
            renderer.bloom_chain_size() == Some((8, 8)),
            "开着时链必须跟着场景尺寸存在：{:?}",
            renderer.bloom_chain_size()
        );

        renderer.set_bloom(BloomSettings {
            intensity: 0.0,
            ..BloomSettings::default()
        });
        let stats = renderer.render(&context, &texture, &world).unwrap();
        assert!(
            stats.passes == 2,
            "关掉后只该有场景 + tone-map：{}",
            stats.passes
        );
        assert!(
            renderer.bloom_chain_size().is_none(),
            "关掉后链必须整份释放：{:?}",
            renderer.bloom_chain_size()
        );
    }
}
