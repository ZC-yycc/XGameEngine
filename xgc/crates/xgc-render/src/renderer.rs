//! 帧渲染入口：DrawList → 线性 HDR 场景 → 可选光晕 → 统一 tone-map → 可选 FXAA → 显示空间 UI。

use std::{collections::HashMap, sync::Arc};

use super::assets::MeshCache;
use super::bloom::BloomStage;
use super::camera::Mat4;
use super::draw::{build_draw_list_for_camera, DrawList};
use super::frame_color::compose_colors;
use super::frame_uniform::{create_frame_bind, FrameLighting, FrameTextures};
use super::fxaa::FxaaStage;
use super::gpu::{GpuContext, GpuError};
use super::gpu_mesh::GpuMeshCache;
use super::image::ImageData;
use super::instanced::InstancedRequest;
use super::pipeline::{RenderCache, TrianglePipeline};
use super::prefetch::{
    model_distances, nearest_unloaded_model, ModelPrefetch, PrefetchGpu, PrefetchOutcome,
    PREFETCH_DEPTH, PREFETCH_RADIUS,
};
use super::texture::TexturePipeline;
use xgc_world::{
    AnimationLayers, Animator, LodGroup, MeshRenderer, Morph, Parent, Skeleton, SkeletonPose,
    UiLayoutTree, Velocity, World,
};

use super::skinned::{supports_gpu_skin, GpuSkinMeshCache, SkinnedPipeline};
use super::sky::sky_irradiance;
use scene_target::{DepthTarget, SceneTarget};
use xgc_base::render_settings::{
    BloomSettings, FxaaSettings, ShadowSettings, SkySettings, SsaoSettings, TaaSettings,
    ToneMapMode, DEFAULT_SHADOW_RESOLUTION, EXPOSURE_DEFAULT,
};
mod hdr;
mod scene_target;
mod settings;
mod shadow_prep;
mod sky_pass;
mod ssao_pass;
mod taa_pass;
use taa_pass::CameraMatrices;
mod ui;
mod view;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    pub draws: usize,
    pub draw_calls: usize,
    /// 由相机和各级方向光视锥实际省下的实例数，后者按级累加。
    pub culled_instances: usize,
    pub culled_shadow_instances: usize,
    pub ui_draws: usize,
    /// 逻辑渲染阶段数；不等于底层 wgpu RenderPass 个数。
    pub passes: usize,
    /// 本帧为蒙皮 uniform 竞技场（palette / model）新建的 GPU 缓冲数：同尺寸下恒 0。
    ///
    /// 只统主场景那两张竞技场；阴影 pass 侧另见 [`Self::shadow_skin_uniform_buffers`]。
    pub skin_uniform_buffers: usize,
    /// 本帧为阴影 pass 的蒙皮竞技场（palette / model）新建的 GPU 缓冲数：同尺寸下恒 0。
    pub shadow_skin_uniform_buffers: usize,
    /// 本帧实际绘制的方向光阴影级联数和底层绘制调用数（包含 GPU 蒙皮）。
    pub directional_shadow_passes: usize,
    pub directional_shadow_draw_calls: usize,
    /// 点光立方体阴影的逐面投射体数（六面 × 投射体）。
    pub point_shadow_draw_calls: usize,
    /// 预过滤环境立方体本帧跑的 pass 数：天空设置没变恒 0，首次建 30 级面 + 1 张 BRDF 表。
    pub env_map_passes: usize,
}

/// 上一次全量预取扫描的输入指纹：只有在"上次已确认半径内没有可预取模型"且
/// 指纹（相机位置、世界候选数、缓存大小、在飞数）完全未变时才跳过下一次扫描。
///
/// 大静态场景（50k 实体共用一个已驻留模型）每帧全量扫世界是纯开销；流式场景
/// 相机每帧移动、缓存插入/淘汰也都会改变指纹，照常扫描（S5 只有 128 个实体）。
#[derive(Clone, Copy, PartialEq)]
struct PrefetchScan {
    eye: [f32; 3],
    renderers: usize,
    lod_groups: usize,
    cache_len: usize,
    cache_bytes: usize,
    inflight: usize,
}

pub struct Renderer {
    cache: RenderCache,
    visibility: super::visibility::Visibility,
    meshes: MeshCache,
    gpu_meshes: GpuMeshCache,
    skin_meshes: GpuSkinMeshCache,
    /// 后台预取池：把"接下来最可能可见"的模型提前读盘 / 解码 / 上传。
    model_prefetch: ModelPrefetch,
    prefetch_wait: std::time::Duration,
    /// 最近一次"扫描后已无候选"的输入指纹；命中则跳过全量世界扫描。
    prefetch_scan: Option<PrefetchScan>,
    static_draw_cache: Option<StaticDrawCache>,
    /// 每次重建都换代，主场景与阴影即使隔帧才启用，也能识别旧实例缓冲。
    static_generation: u64,
    animated_poses: super::animated_pose::PoseCache,
    skin_palette_scratch: Vec<Vec<u8>>,
    skinned: Option<(wgpu::TextureFormat, u32, SkinnedPipeline)>,
    sky_pipeline: Option<(wgpu::TextureFormat, u32, super::sky_draw::SkyPipeline)>,
    shadow: Option<super::shadow::ShadowTarget>,
    /// 基色贴图绑定：1×1 白纹理兜底，随第一次渲染惰性创建。
    textures: Option<super::texture_bind::TextureBinding>,
    /// 真字体图集（CPU）与它的 GPU 贴图 / 绘制管线（UI 文本用）。
    font: Option<super::font::FontAtlas>,
    font_texture: Option<(u64, wgpu::Texture)>,
    text_pipeline: Option<(wgpu::TextureFormat, super::text_draw::TextPipeline)>,
    /// 本帧要画的粒子（模拟层在帧循环里算好，渲染只消费四边形）。
    particles: Vec<xgc_world::ParticleQuad>,
    particle_pipeline: Option<(wgpu::TextureFormat, u32, super::particles::ParticlePipeline)>,
    hdr: Option<hdr::HdrStage>,
    /// 显式指定的场景采样数；`None` 跟适配器（`GpuContext::scene_sample_count`）。
    sample_count: Option<u32>,
    lod_bias: f32,
    /// 画面设置里的曝光（`render.exposure`，缺省 1.0）：曲线前的线性光乘子。
    exposure: f32,
    tone_map: ToneMapMode,
    shadow_resolution: u32,
    /// 画面设置里的光晕节：开着时场景在 tone-map 前多跑一遍三级光晕链。
    bloom: BloomSettings,
    bloom_stage: Option<BloomStage>,
    /// 画面设置里的 FXAA 节：开着时 tone-map 先写 LDR scratch，再由 FXAA 平滑到显示目标。
    fxaa: FxaaSettings,
    fxaa_stage: Option<FxaaStage>,
    depth: Option<DepthTarget>,
    images: HashMap<String, Option<ImageData>>,
    ui_layout: UiLayoutTree,
    ui_overlay: Option<(wgpu::TextureFormat, TrianglePipeline)>,
    ui_pipeline: Option<(wgpu::TextureFormat, TexturePipeline)>,
    ui_textures: HashMap<String, Option<wgpu::Texture>>,
    clear_color: wgpu::Color,
    /// 画面设置里的天空节：开着时环境照明多一份天空漫反射 IBL。
    sky: SkySettings,
    /// 画面设置里的阴影画质（软阴影 / 级间混合）：默认全 0，走老路径逐位不变。
    shadow_settings: ShadowSettings,
    /// 画面设置里的时间抗锯齿：默认关，关着时不建历史、相机不抖动。
    taa: TaaSettings,
    taa_stage: Option<crate::taa::TaaStage>,
    /// 画面设置里的 SSAO 节：开着时场景色在光晕之前先乘一遍遮蔽。
    ssao: SsaoSettings,
    ssao_stage: Option<crate::ssao::SsaoStage>,
    /// 解析天空的 GPU 预过滤（环境镜面 split-sum 的第一项）与 BRDF 表（第二项）。
    env_map: Option<crate::env_map::EnvMapStage>,
}

struct StaticDrawCache {
    versions: Vec<u64>,
    selected: Option<xgc_base::EntityId>,
    list: Arc<DrawList>,
    bounds: Option<crate::shot::Bounds>,
}

fn static_draw_world(world: &World) -> bool {
    world.count::<Velocity>() == 0
        && world.count::<Animator>() == 0
        && world.count::<AnimationLayers>() == 0
        && world.count::<Skeleton>() == 0
        && world.count::<SkeletonPose>() == 0
        && world.count::<Morph>() == 0
        && world.count::<Parent>() == 0
        // 只有 LOD 需要按机位和距离偏置重选模型。
        && world.count::<LodGroup>() == 0
}

fn scissor_rect(clip: [f32; 4], viewport: [f32; 2]) -> Option<[u32; 4]> {
    let x = clip[0].max(0.0).min(viewport[0]) as u32;
    let y = clip[1].max(0.0).min(viewport[1]) as u32;
    let right = (clip[0] + clip[2]).max(0.0).min(viewport[0]) as u32;
    let bottom = (clip[1] + clip[3]).max(0.0).min(viewport[1]) as u32;
    if right <= x || bottom <= y {
        None
    } else {
        Some([x, y, right - x, bottom - y])
    }
}

impl Renderer {
    pub fn new(meshes: MeshCache) -> Self {
        Self {
            cache: RenderCache::new(),
            visibility: Default::default(),
            meshes,
            gpu_meshes: GpuMeshCache::new(),
            skin_meshes: GpuSkinMeshCache::new(),
            model_prefetch: ModelPrefetch::new(),
            prefetch_wait: std::time::Duration::ZERO,
            prefetch_scan: None,
            static_draw_cache: None,
            static_generation: 0,
            animated_poses: super::animated_pose::PoseCache::default(),
            skin_palette_scratch: Vec::new(),
            skinned: None,
            sky_pipeline: None,
            shadow: None,
            textures: None,
            font: None,
            font_texture: None,
            text_pipeline: None,
            particles: Vec::new(),
            particle_pipeline: None,
            hdr: None,
            sample_count: None,
            lod_bias: 1.0,
            exposure: EXPOSURE_DEFAULT,
            tone_map: ToneMapMode::default(),
            shadow_resolution: DEFAULT_SHADOW_RESOLUTION,
            bloom: BloomSettings::default(),
            bloom_stage: None,
            fxaa: FxaaSettings::default(),
            fxaa_stage: None,
            depth: None,
            images: HashMap::new(),
            ui_layout: UiLayoutTree::default(),
            ui_overlay: None,
            ui_pipeline: None,
            ui_textures: HashMap::new(),
            clear_color: wgpu::Color::BLACK,
            sky: SkySettings::default(),
            shadow_settings: ShadowSettings::default(),
            taa: TaaSettings::default(),
            taa_stage: None,
            ssao: SsaoSettings::default(),
            ssao_stage: None,
            env_map: None,
        }
    }

    /// 清屏色以线性值写入 HDR 场景，和几何 / 天空 / 粒子一起在帧末 tone-map。
    pub fn set_clear_color(&mut self, color: [f64; 4]) {
        self.clear_color = wgpu::Color {
            r: color[0],
            g: color[1],
            b: color[2],
            a: color[3],
        };
    }

    pub fn meshes(&self) -> &MeshCache {
        &self.meshes
    }

    /// 上一帧因可见模型尚在预取而等待结果的总时间，含交接，不含入缓存。
    /// 无等待的帧不读时钟。单列耗时，保持 RenderStats 的逐次相等语义。
    pub fn visible_prefetch_wait(&self) -> std::time::Duration {
        self.prefetch_wait
    }

    pub fn gpu_mesh_count(&self) -> usize {
        self.gpu_meshes.len()
    }

    /// 已上传的 GPU 蒙皮网格数；测试 / 诊断用来确认没有静默退回 CPU 形变。
    pub fn gpu_skin_mesh_count(&self) -> usize {
        self.skin_meshes.len()
    }

    /// 场景 pass 的采样数：`None` 跟适配器判定（常见 4×），`Some(1)` 是显式关掉
    /// （测试里的"硬边"前提、以及将来质量档位都要它）。
    pub fn set_particles(&mut self, quads: Vec<xgc_world::ParticleQuad>) {
        self.particles = quads;
    }

    /// 场景 pass 的采样数：`1` = 关 MSAA，其它值取适配器支持的最高档（4×）。
    /// 改档会丢掉深度缓存，管线 / HDR 多采样目标按采样数缓存的键自动重建。
    pub fn set_sample_count(&mut self, count: u32) {
        let count = if count > 1 {
            crate::msaa::PREFERRED_SAMPLE_COUNT
        } else {
            1
        };
        if self.sample_count != Some(count) {
            self.sample_count = Some(count);
            self.depth = None;
        }
    }

    /// 帧光照 = 场景灯 + 天空漫反射 IBL（开着才算，太阳取场景主方向光）。
    fn frame_lighting(&self, world: &World, eye: [f32; 3]) -> FrameLighting {
        let environment = world.environment();
        let sun = environment.sun().map(|light| {
            let [x, y, z] = light.normalized_direction();
            ([-x, -y, -z], light.color)
        });
        FrameLighting::from_environment(environment, eye).with_sky(sky_irradiance(&self.sky, sun))
    }

    /// 接收一条预取结果：CPU 侧插入缓存（已驻留则丢弃），GPU 侧替换 / 插入。
    fn accept_prefetch(&mut self, outcome: PrefetchOutcome) {
        let PrefetchOutcome { model, result } = outcome;
        let Ok(prefetched) = result else {
            // 失败不在这里报错：模型真正可见时同步 `get` 会按原路径给出错误。
            return;
        };
        if self.meshes.insert_prefetched(&model, prefetched.mesh) {
            // 同一个模型可能刚从 CPU 缓存淘汰、旧 GPU 资源还在；先清再挂新的。
            self.gpu_meshes.remove_model(&model);
            self.gpu_meshes.insert_prepared(model, prefetched.gpu);
        }
    }

    fn drain_prefetch(&mut self) {
        while let Some(outcome) = self.model_prefetch.try_take() {
            self.accept_prefetch(outcome);
        }
    }

    /// 把 `MeshCache` 的淘汰同步到 GPU 侧：被淘汰的模型连同它的形变条目一起释放。
    fn sync_gpu_evictions(&mut self) {
        for model in self.meshes.drain_evicted() {
            // 同一帧里刚淘汰又被预取插回的模型不能再删一次。
            if self
                .static_draw_cache
                .as_ref()
                .is_some_and(|cache| cache.list.items[0].model.as_ref() == model)
            {
                self.static_draw_cache = None;
            }
            if !self.meshes.contains(&model) {
                self.gpu_meshes.remove_model(&model);
                self.skin_meshes.remove(&model);
            }
        }
    }

    /// 最近多少帧内访问过的模型受淘汰保护。流式遍历里约等于一个分区的驻留周期；
    /// 旧条目优先被淘汰，保护窗口内的模型只有在前者都淘汰完仍超预算时才按距离动。
    const RECENT_MODEL_FRAMES: u64 = 64;

    /// 按预算收敛模型缓存：先淘汰"最近没用过且离相机最远"的模型，再同步 GPU 侧。
    ///
    /// 距离由 `model_distances` 给出（不在此帧绘制候选里的模型按 `INFINITY`）。
    /// 在帧内调用时，本帧 `get` 过的模型受 `pinned` 保护，不会被自己这帧踢掉。
    fn trim_models(&mut self, world: &World, eye: [f32; 3]) {
        if self.meshes.bytes() > self.meshes.budget_bytes() {
            let distances = model_distances(world, eye, self.lod_bias);
            self.meshes
                .evict_over_budget_with(None, Self::RECENT_MODEL_FRAMES, |model| {
                    distances.get(model).copied().unwrap_or(f32::INFINITY)
                });
        }
        self.sync_gpu_evictions();
    }

    /// 本帧可见模型若正在后台预取，就在这里等它落地（替代同步读盘 + 解码 + 上传）。
    fn await_visible_prefetch(&mut self, list: &DrawList) {
        // 没有在飞任务时不用逐 item 查表：50k 实体的静态场景每帧省一次全列表扫描。
        if self.model_prefetch.inflight_len() == 0 {
            return;
        }
        for item in &list.items {
            if self.model_prefetch.is_inflight(&item.model) {
                let start = std::time::Instant::now();
                let result = self.model_prefetch.wait_for(&item.model);
                self.prefetch_wait += start.elapsed();
                if let Some(outcome) = result {
                    self.accept_prefetch(outcome);
                }
            }
        }
    }

    /// 当前全量预取扫描的输入指纹（见 [`PrefetchScan`]）。
    fn prefetch_key(&self, world: &World, eye: [f32; 3]) -> PrefetchScan {
        PrefetchScan {
            eye,
            renderers: world.count::<MeshRenderer>(),
            lod_groups: world.count::<LodGroup>(),
            cache_len: self.meshes.len(),
            cache_bytes: self.meshes.bytes(),
            inflight: self.model_prefetch.inflight_len(),
        }
    }

    /// 把在飞名额补满：按"离相机最近且尚未驻留"依次交给后台 worker 池。
    ///
    /// 每帧只在 `end_model_frame` 调一次。上次扫描已确认半径内没有候选、且输入
    /// 指纹未变时直接返回：50k 静态单模型场景首帧扫一次后稳态零扫描；流式场景
    /// 相机每帧移动，指纹变化照常扫描（S5 仅 128 个实体）。
    fn fill_prefetch(&mut self, context: &GpuContext, world: &World, eye: [f32; 3]) {
        // 无 LOD，所有候选都指向同一已驻留模型，移动相机也不会产生预取项。
        if self
            .static_draw_cache
            .as_ref()
            .is_some_and(|cache| cache.list.len() == world.count::<MeshRenderer>())
            || self.prefetch_scan == Some(self.prefetch_key(world, eye))
        {
            return;
        }
        while self.model_prefetch.inflight_len() < PREFETCH_DEPTH {
            let Some(textures) = self.textures.as_ref() else {
                return;
            };
            let Some(model) = nearest_unloaded_model(
                world,
                eye,
                self.lod_bias,
                PREFETCH_RADIUS,
                &self.meshes,
                &self.model_prefetch,
            ) else {
                // 半径内已无可预取模型：记下指纹，输入不变就不再全量扫描。
                self.prefetch_scan = Some(self.prefetch_key(world, eye));
                return;
            };
            let assets = self.meshes.assets();
            let gpu = PrefetchGpu {
                device: context.device_handle(),
                queue: context.queue_handle(),
                textures: textures.clone(),
            };
            if !self.model_prefetch.start(model, assets, gpu) {
                return;
            }
        }
        // 在飞名额已满（不是"没有候选"）：下次仍要扫描，清掉短路指纹。
        self.prefetch_scan = None;
    }

    /// 帧开始：清本帧驻留标记、接收已完成的预取、按预算收敛。
    ///
    /// 预取发起只在帧末做一次（`end_model_frame`）：首帧渲染完才发第一批任务，
    /// 避免 worker 和首帧管线创建争 wgpu 设备锁 / CPU。
    fn begin_model_frame(&mut self, world: &World, eye: [f32; 3]) {
        self.prefetch_wait = std::time::Duration::ZERO;
        self.meshes.begin_frame();
        self.drain_prefetch();
        self.trim_models(world, eye);
    }

    /// 帧结束：解除固定、收预取结果、按距离 + 预算淘汰、补满预取名额。
    fn end_model_frame(&mut self, context: &GpuContext, world: &World, eye: [f32; 3]) {
        self.meshes.end_frame();
        self.drain_prefetch();
        self.trim_models(world, eye);
        self.fill_prefetch(context, world, eye);
    }

    /// 抽 DrawList 并合成最终颜色：模型材质因子 × 实体材质在前，选择高亮在后。
    fn prepared_list(
        &mut self,
        world: &World,
        eye: [f32; 3],
        selected: Option<xgc_base::EntityId>,
    ) -> Result<Arc<DrawList>, GpuError> {
        let cacheable = static_draw_world(world);
        if let Some(cache) = &self.static_draw_cache {
            if cacheable
                && cache.selected == selected
                && world
                    .archetype_versions::<MeshRenderer>()
                    .eq(cache.versions.iter().copied())
            {
                return Ok(Arc::clone(&cache.list));
            }
        }
        // 加载失败也不能让帧末预取沿用前一个世界的驻留判断。
        if self.static_draw_cache.take().is_some() {
            self.prefetch_scan = None;
        }
        let mut list = build_draw_list_for_camera(world, eye, self.lod_bias);
        // 预取若恰好命中本帧可见模型，在这里等它落地，避免 `compose_colors` 走同步读盘。
        self.await_visible_prefetch(&list);
        compose_colors(&mut self.meshes, &mut list, selected)
            .map_err(|err| GpuError::Mesh(err.to_string()))?;
        if !cacheable {
            super::animated_pose::resolve(&mut self.meshes, &mut list, &mut self.animated_poses)?;
        }
        // 本帧可见模型已全部 `get` 并固定；此刻收敛预算，只淘汰本帧没用到且
        // 离相机远的旧模型（含被预取挤出来的条目），不会踢到正在画的模型。
        self.trim_models(world, eye);
        let mesh = if cacheable
            && list.single_model()
            && !list.has_pose()
            && list.len() >= super::visibility::MIN_INSTANCES
        {
            self.meshes
                .get(&list.items[0].model)
                .map_err(|err| GpuError::Mesh(err.to_string()))?
        } else {
            None
        };
        self.visibility.rebuild(&list, mesh);
        let list = Arc::new(list);
        if cacheable
            && list.single_model()
            && list
                .items
                .first()
                .is_some_and(|item| self.meshes.contains(&item.model))
        {
            self.static_generation = self.static_generation.wrapping_add(1);
            self.static_draw_cache = Some(StaticDrawCache {
                versions: world.archetype_versions::<MeshRenderer>().collect(),
                selected,
                list: Arc::clone(&list),
                bounds: None,
            });
        }
        Ok(list)
    }

    fn static_instance_key(&self) -> Option<u64> {
        self.static_draw_cache
            .as_ref()
            .map(|_| self.static_generation)
    }

    fn draw_particles(
        &mut self,
        context: &GpuContext,
        view: &wgpu::TextureView,
        target: SceneTarget,
        view_proj: Mat4,
        camera_pos: [f32; 3],
        clear_target: bool,
    ) -> Result<usize, GpuError> {
        if self.particles.is_empty() {
            return Ok(0);
        }
        if self
            .particle_pipeline
            .as_ref()
            .is_none_or(|(current, count, _)| {
                *current != target.format || *count != target.sample_count
            })
        {
            self.particle_pipeline = Some((
                target.format,
                target.sample_count,
                super::particles::ParticlePipeline::new(
                    context,
                    target.format,
                    target.sample_count,
                ),
            ));
        }
        let depth = &self.depth.as_ref().unwrap().view;
        let Some((_, _, pipeline)) = self.particle_pipeline.as_ref() else {
            return Ok(0);
        };
        let quads = std::mem::take(&mut self.particles);
        let clear = clear_target.then(|| self.scene_clear_color());
        let request = super::particles::ParticleDrawRequest {
            view,
            depth,
            view_proj,
            camera_pos,
            quads: &quads,
            clear,
        };
        let drawn = pipeline
            .draw(context, &request)
            .map_err(GpuError::Pipeline)?;
        Ok(drawn)
    }

    fn render_list(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        list: &DrawList,
        cameras: CameraMatrices,
        mut lighting: FrameLighting,
    ) -> Result<RenderStats, GpuError> {
        let CameraMatrices {
            scene: view_proj,
            shadow: shadow_view_proj,
        } = cameras;
        self.ensure_frame_targets(context, target)?;
        let clear_color = self.scene_clear_color();
        let views = self.hdr_scene_views(context, self.scene_sample_count(context));
        let format = target.format();
        let sample_count = views.sample_count;
        let scene_view = &views.view;
        let resolve_view = views.resolve.as_ref();
        // 阴影从完整列表独立筛选，不用相机可见集排除画面外投射体。
        // 拟合用**未抖动**矩阵（TAA 的抖动只叠在相机上，见 `taa_pass.rs`）。
        self.visibility.prepare(context, list.len(), view_proj);
        let prepared = self.prepare_shadow(
            context,
            world,
            list,
            shadow_view_proj,
            lighting.eye,
            self.shadow_settings.cascade_blend,
        )?;
        let static_instance_key = self.static_instance_key();
        let textures = self.textures.as_ref().unwrap();
        let shadow_matrix = prepared.cascades;
        let point_shadow = prepared.point;
        lighting = lighting
            .with_shadow(shadow_matrix)
            .with_shadow_quality(
                self.shadow_settings.softness,
                self.shadow_settings.cascade_blend,
            )
            .with_point_shadow(point_shadow);
        let shadow_target = self.shadow.as_ref().unwrap();
        let (shadow_view, shadow_sampler) = shadow_target.sample_source(shadow_matrix.is_some());
        let point_shadow_view = shadow_target.point_shadow_source(point_shadow.is_some());
        // 环境镜面项：解析天空 → GGX 5 级预过滤立方体 + BRDF 积分表（设置不变时零 pass）。
        //
        // 天空关着也建一次（约 1 MiB 纹理 + 两条管线）：帧绑定组的 4 / 5 / 6 槽必须始终
        // 有合法视图；着色端有 `sky_params.x > 0.5` 守卫，关着不采样，所以画面逐字节不变。
        if self.env_map.is_none() {
            self.env_map = Some(crate::env_map::EnvMapStage::new(context));
        }
        let sun = world.environment().sun().map(|light| {
            let [x, y, z] = light.normalized_direction();
            ([-x, -y, -z], light.color)
        });
        let env_map_passes = self
            .env_map
            .as_mut()
            .map(|stage| stage.prepare(context, &self.sky, sun))
            .unwrap_or(0);
        let (env_cube, brdf_lut, env_sampler) = self.env_map.as_ref().unwrap().views();
        let depth = &self.depth.as_ref().unwrap().view;
        let draws = list.len();
        // 全静态场景（没有任何 SkeletonPose）不可能走 GPU 蒙皮路径：直接把整条 items
        // 交给 cpu_list，省掉 50k 份 DrawItem 的二次分配与搬移。带姿态项的场景仍走
        // 原来的逐项分流，行为与错误次序不变。
        let has_pose = list.has_pose();
        let mut gpu_indices = Vec::new();
        let owned_cpu = if !has_pose {
            None
        } else {
            let mut cpu_items = Vec::with_capacity(list.items.len());
            for (index, item) in list.items.iter().enumerate() {
                let loaded = self
                    .meshes
                    .get(&item.model)
                    .map_err(|err| GpuError::Mesh(err.to_string()))?;
                let morph_active = loaded.is_some_and(|mesh| {
                    super::morph::has_displacement(
                        super::morph::effective_weights(mesh, item).as_deref(),
                    )
                });
                let gpu_skin = if let Some(pose) = item.pose.as_deref() {
                    // 设备 binding 上限装不下 16 KiB palette 时必须退回 CPU；有效形变
                    // 权重也走 CPU（GPU 蒙皮 shader 不读形变目标）。
                    !morph_active
                        && context.supports_full_skin_palette()
                        && loaded.is_some_and(|mesh| supports_gpu_skin(mesh, pose))
                } else {
                    false
                };
                if gpu_skin {
                    gpu_indices.push(index);
                } else {
                    cpu_items.push(item.clone());
                }
            }
            Some(super::draw::DrawList::from_sorted_items(cpu_items))
        };
        let cpu_list = owned_cpu.as_ref().unwrap_or(list);
        let mut request = InstancedRequest {
            view: scene_view,
            sample_count,
            format,
            list: cpu_list,
            meshes: &mut self.meshes,
            gpu_meshes: &mut self.gpu_meshes,
            view_proj,
            lighting,
            shadow_view,
            shadow_sampler,
            point_shadow_view,
            env_cube,
            brdf_lut,
            env_sampler,
            depth,
            clear_color,
            textures,
            static_cache_key: static_instance_key,
            indices: self.visibility.main(),
        };
        let mut draw_calls = self.cache.draw_list_instanced(context, &mut request)?;
        let mut skin_uniform_buffers = 0usize;
        if !gpu_indices.is_empty() {
            if self
                .skinned
                .as_ref()
                .is_none_or(|(current, count, _)| *current != format || *count != sample_count)
            {
                self.skinned = Some((
                    format,
                    sample_count,
                    context.create_skinned_pipeline(format, true, textures.layout(), sample_count),
                ));
            }
            let pipeline = &mut self.skinned.as_mut().unwrap().2;
            // 第一遍：上传本条需要的蒙皮网格并算好 palette（上传会可变借用缓存）。
            // 同一帧内动画输入相同的角色共用姿态组，palette 也只转码一次。
            for palette in &mut self.skin_palette_scratch {
                palette.clear();
            }
            let mut resolved: Vec<(usize, usize)> = Vec::with_capacity(gpu_indices.len());
            for &index in &gpu_indices {
                let item = &list.items[index];
                let Some(mesh) = self
                    .meshes
                    .get(&item.model)
                    .map_err(|err| GpuError::Mesh(err.to_string()))?
                else {
                    continue;
                };
                if mesh.positions.is_empty() {
                    continue;
                }
                self.skin_meshes
                    .upload(context, &item.model, mesh, textures);
                let inverse_bind = mesh
                    .skin
                    .as_ref()
                    .map(|skin| skin.inverse_bind.as_slice())
                    .unwrap_or(&[]);
                let group = self.animated_poses.group(item.entity).unwrap_or(index);
                while self.skin_palette_scratch.len() <= group {
                    self.skin_palette_scratch
                        .push(Vec::with_capacity(super::skinned::MAX_JOINTS_BYTES));
                }
                if self.skin_palette_scratch[group].is_empty() {
                    super::skinned::palette_bytes_into(
                        &mut self.skin_palette_scratch[group],
                        item.pose.as_deref().unwrap_or(&[]),
                        inverse_bind,
                    );
                }
                resolved.push((index, group));
            }
            // 第二遍：只读缓存组出整批 draw，一批共用一个 frame binding / 一次提交。
            let mut batch = Vec::with_capacity(resolved.len());
            for (index, group) in &resolved {
                let item = &list.items[*index];
                let Some(gpu_mesh) = self.skin_meshes.get(&item.model) else {
                    continue;
                };
                batch.push(super::skinned::SkinnedDraw {
                    mesh: gpu_mesh,
                    palette: &self.skin_palette_scratch[*group],
                    model: item.transform,
                    color: item.color,
                    metallic: item.metallic,
                    roughness: item.roughness,
                });
            }
            if !batch.is_empty() {
                let frame_bind = create_frame_bind(
                    context,
                    pipeline.frame_layout(),
                    view_proj,
                    &lighting,
                    FrameTextures {
                        shadow: shadow_view,
                        shadow_sampler,
                        point_shadow: point_shadow_view,
                        env_cube,
                        brdf_lut,
                        env_sampler,
                    },
                );
                let skinned = pipeline.draw_batch(
                    context,
                    &super::skinned::SkinnedBatchRequest {
                        view: scene_view,
                        depth,
                        clear: draw_calls == 0,
                        clear_color,
                        frame_bind: &frame_bind,
                        draws: &batch,
                    },
                )?;
                draw_calls += skinned.draws;
                skin_uniform_buffers += skinned.uniform_buffers;
            }
        }
        if self.sky.enabled {
            // 没有场景 draw 时实例化 pass 提前返回、没清深度：天空 pass 自己清成 1.0，否则只能 Load。
            self.draw_sky(
                context,
                scene_view,
                SceneTarget {
                    format,
                    sample_count,
                },
                view_proj,
                &lighting,
                draws == 0,
            );
        }
        // 粒子画在几何 / 天空之后、UI 之前：要被几何遮住，又要参与色调映射。
        draw_calls += self.draw_particles(
            context,
            scene_view,
            SceneTarget {
                format,
                sample_count,
            },
            view_proj,
            lighting.eye,
            draws == 0 && !self.sky.enabled,
        )?;
        // 场景各 pass 都不带 resolve（否则每个 pass 都多一次全屏拷贝），收尾做一次。
        if let Some(resolve) = resolve_view {
            context.resolve_scene_view(scene_view, resolve);
        }
        let (culled_instances, culled_shadow_instances) = self
            .visibility
            .culled(draws, prepared.stats.directional_passes);
        Ok(RenderStats {
            culled_instances,
            culled_shadow_instances,
            draws,
            draw_calls,
            ui_draws: 0,
            // HDR 场景即使没有 draw 也会清色；随后帧入口再计一次 tone-map。
            passes: 1,
            skin_uniform_buffers,
            shadow_skin_uniform_buffers: prepared.stats.skin_uniform_buffers,
            directional_shadow_passes: prepared.stats.directional_passes,
            directional_shadow_draw_calls: prepared.stats.directional_draw_calls,
            point_shadow_draw_calls: prepared.stats.point_draw_calls,
            env_map_passes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::static_draw_world;
    use xgc_world::{
        Animator, GlobalTransform, LodGroup, MeshRenderer, Transform, Velocity, World,
    };

    #[test]
    fn static_draw_cache_accepts_unchanging_render_entities() {
        let mut world = World::new();
        world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            MeshRenderer {
                model: "builtin://cube".into(),
            },
        ));
        assert!(static_draw_world(&world));
    }

    #[test]
    fn static_draw_cache_rejects_runtime_animation_and_velocity() {
        let mut world = World::new();
        world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            Animator::default(),
        ));
        assert!(!static_draw_world(&world));

        let mut world = World::new();
        world.spawn((
            Transform::default(),
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            GlobalTransform::default(),
            Velocity::default(),
        ));
        assert!(!static_draw_world(&world));

        let mut world = World::new();
        world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            LodGroup::default(),
        ));
        assert!(!static_draw_world(&world));
    }
}

#[cfg(test)]
mod static_tests;
