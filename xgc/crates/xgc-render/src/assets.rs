//! 渲染资产读取入口。项目文件统一经资产目录解析，只有模型读取使用搜索根兜底。
//!
//! 模型缓存（顶点 / 索引 / 动画 / 解码后的 RGBA 贴图）按字节预算有界驻留，
//! 超出预算时淘汰：流式遍历一个 2 GiB 场景时，缓存只保留当前可见分区附近的
//! 若干模型，而不是把整份资产钉在进程里。淘汰只是丢弃可重建的缓存项（回访时
//! 从磁盘重新读取并解码，结果逐字节一致），不改变场景、回放或画面语义；正在
//! 渲染的当前帧模型通过 `begin_frame` 固定，不会被同帧淘汰。
//!
//! 淘汰优先级由 Renderer 在帧末给出（离相机最远者先走，最近 64 帧用过的模型
//! 受保护）：流式遍历回程时，缓存里"去程用过、回程还没轮到"的模型在 LRU 看来
//! 很旧，但距离相机很近；纯 LRU 会把它们先踢掉，导致回程刚走到就 miss。没有
//! 世界上下文的单独调用方（`set_budget_bytes` / 非帧内插入）仍退回 LRU。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use xgc_asset::{AssetCatalog, AssetPaths, ReadPathError, SearchPaths};
use xgc_world::{Animator, RootMotion, RootMotionLibrary, World};

use super::glb::{MeshError, ModelSource};
use super::image::ImageData;
use super::mesh::{builtin_mesh, Mesh};
use super::prefetch::{trace, trace_wall_ms};

mod import;
mod materials;
pub(crate) use import::Batch;
pub(crate) use materials::Materials;
mod release;
use release::TextureRelease;

/// 模型缓存默认预算：512 MiB。
///
/// 流式遍历的峰值工作集上限由它决定：S5 夹具单个 2048² RGBA8 贴图模型约
/// 16.8 MB，512 MiB 可驻留约 31 个（当前可见分区 + 邻近分区的预取与回访
/// 命中），其余按 LRU 淘汰。调大预算能提高回访命中率，但峰值工作集随之上移；
/// 这是"内存有界"与"回访少读盘"之间的旋钮，不是正确性参数。
pub const MODEL_CACHE_BUDGET_BYTES: usize = 512 * 1024 * 1024;

/// 一个驻留模型的记账：`bytes` 是保守估算的堆占用，`last_used` 是逻辑时钟
/// （同帧内 LRU 的平手裁决），`last_frame` 是最近一次被访问 / 插入时的帧号
/// （"最近若干帧"保护窗口用）。
struct CachedMesh {
    mesh: Mesh,
    // 驻留期间网格不可变。把空网格的结果也记住，替换或淘汰时随条目一起丢弃。
    bounds: std::sync::OnceLock<Option<crate::shot::Bounds>>,
    bytes: usize,
    last_used: u64,
    last_frame: u64,
}

type DecodeFailure = std::sync::Arc<dyn Fn(&str, &[u8], &MeshError) + Send + Sync>;

/// 同步导入、并行导入和预取共享读路径与诊断，工作线程不持有缓存。
#[derive(Clone)]
pub(crate) struct ModelReader {
    pub(crate) paths: AssetPaths,
    failure: Option<DecodeFailure>,
}

impl ModelReader {
    fn load(&self, model: &str) -> Result<Option<Mesh>, MeshError> {
        if model.starts_with("builtin://") {
            return Ok(builtin_mesh(model));
        }
        match self.paths.resolve(model) {
            Ok(path) => self
                .decode(model, ModelSource::read(&self.paths, &path)?)
                .map(Some),
            Err(ReadPathError::Missing { .. }) => Ok(None),
            Err(err) => Err(mesh_path_error(err)),
        }
    }

    pub(crate) fn decode(&self, model: &str, source: ModelSource) -> Result<Mesh, MeshError> {
        source.decode_with(|bytes, err| {
            if let Some(report) = &self.failure {
                report(model, bytes, err);
            }
        })
    }
}

pub struct MeshCache {
    pub(crate) reader: ModelReader,
    meshes: HashMap<String, CachedMesh>,
    pub(crate) materials: Materials,
    budget_bytes: usize,
    bytes: usize,
    clock: u64,
    frame: u64,
    /// 帧内访问和插入都写 last_frame。帧结束立即解除保护，保留 LRU 访问顺序。
    in_frame: bool,
    /// 自上次 `drain_evicted` 以来被淘汰的模型名；Renderer 据此同步清 GPU 侧。
    evicted: Vec<String>,
    release: TextureRelease,
}

impl MeshCache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self::with_assets(AssetPaths::new(root, SearchPaths::default(), None))
    }

    pub fn with_catalog(root: impl Into<PathBuf>, catalog: AssetCatalog) -> Self {
        Self::with_assets(AssetPaths::new(root, SearchPaths::default(), Some(catalog)))
    }

    pub fn with_assets(assets: AssetPaths) -> Self {
        Self {
            reader: ModelReader {
                paths: assets,
                failure: None,
            },
            meshes: HashMap::new(),
            materials: Materials::default(),
            budget_bytes: MODEL_CACHE_BUDGET_BYTES,
            bytes: 0,
            clock: 0,
            frame: 0,
            in_frame: false,
            evicted: Vec::new(),
            release: TextureRelease::default(),
        }
    }

    /// 在启动导入前注册。只在 GLB 解码失败的线程上借出模型名和原始字节，
    /// 不重读、不改变错误传播和预取冷却。回调应自行处理诊断写入失败。
    pub fn on_glb_decode_error(
        &mut self,
        report: impl Fn(&str, &[u8], &MeshError) + Send + Sync + 'static,
    ) {
        self.reader.failure = Some(std::sync::Arc::new(report));
    }

    pub fn root(&self) -> &Path {
        self.reader.paths.root()
    }

    pub fn len(&self) -> usize {
        self.meshes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.meshes.is_empty()
    }

    /// 当前驻留模型的预算（字节）。默认 [`MODEL_CACHE_BUDGET_BYTES`]。
    pub fn budget_bytes(&self) -> usize {
        self.budget_bytes
    }

    /// 调整预算并立即按 LRU 收敛到新预算内（`keep` 为空）。
    ///
    /// 缩小预算时淘汰的模型记入 `evicted`，由 Renderer 在安全的帧边界同步清理
    /// GPU 缓存；单独使用 `MeshCache` 的调用方可用 `drain_evicted` 自行处理。
    pub fn set_budget_bytes(&mut self, budget_bytes: usize) {
        self.budget_bytes = budget_bytes;
        self.evict_over_budget(None);
    }

    /// 按 [`mesh_footprint_bytes`] 估算的当前驻留字节数。
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// 已淘汰但尚未被 Renderer 取走的模型名（按淘汰顺序）。
    pub fn drain_evicted(&mut self) -> Vec<String> {
        std::mem::take(&mut self.evicted)
    }

    pub(crate) fn resident(&self, model: &str) -> Option<&Mesh> {
        self.meshes.get(model).map(|entry| &entry.mesh)
    }

    pub(crate) fn resident_bounds(&self, model: &str) -> Option<crate::shot::Bounds> {
        let entry = self.meshes.get(model)?;
        *entry
            .bounds
            .get_or_init(|| crate::shot::Bounds::from_mesh(&entry.mesh))
    }

    pub(crate) fn contains(&self, model: &str) -> bool {
        self.meshes.contains_key(model)
    }

    /// 进入新帧，只有本帧实际访问或插入的模型受保护。
    pub(crate) fn begin_frame(&mut self) {
        if self.frame == u64::MAX {
            // 回绕时不能把历史帧号当成新帧的访问标记。
            for entry in self.meshes.values_mut() {
                entry.last_frame = 0;
            }
            self.frame = 0;
        }
        self.frame += 1;
        self.in_frame = true;
    }

    /// 渲染帧结束：解除固定。淘汰不在这里做 —— Renderer 需要在帧末用"到相机的
    /// 距离"决定淘汰谁（`evict_over_budget_with`），纯 LRU 会在回程踢错模型。
    pub(crate) fn end_frame(&mut self) {
        self.in_frame = false;
    }

    fn pinned(&self, entry: &CachedMesh) -> bool {
        self.in_frame && entry.last_frame == self.frame
    }

    /// 复用绘制列表仍算访问。缺失时让调用方按完整模型与材质重新建表。
    pub(crate) fn touch(&mut self, model: &str) -> bool {
        let Some(entry) = self.meshes.get_mut(model) else {
            return false;
        };
        self.clock += 1;
        entry.last_used = self.clock;
        entry.last_frame = self.frame;
        true
    }

    /// 已缓存则直接返回；builtin 走占位；相对路径按 `.glb` 导入；不存在返回 `None`。
    pub fn get(&mut self, model: &str) -> Result<Option<&Mesh>, MeshError> {
        if self.touch(model) {
            return Ok(self.resident(model));
        }
        let Some(mesh) = self.reader.load(model)? else {
            return Ok(None);
        };
        Ok(self.install(model, mesh))
    }

    fn install(&mut self, model: &str, mesh: Mesh) -> Option<&Mesh> {
        self.insert_loaded(model.to_owned(), mesh);
        self.meshes.get(model).map(|entry| &entry.mesh)
    }

    /// 插入预取完成的模型（CPU 侧）。已驻留则保留旧条目并返回 `false`，
    /// 调用方据此丢弃重复的 GPU 资源，避免覆盖正在使用的绑定组。
    pub(crate) fn insert_prefetched(&mut self, model: &str, mesh: Mesh) -> bool {
        if self.meshes.contains_key(model) {
            return false;
        }
        let bytes = mesh_footprint_bytes(&mesh);
        self.clock += 1;
        let last_used = self.clock;
        let last_frame = self.frame;
        self.meshes.insert(
            model.to_owned(),
            CachedMesh {
                mesh,
                bounds: Default::default(),
                bytes,
                last_used,
                last_frame,
            },
        );
        self.bytes += bytes;
        trace(|| {
            format!(
                "wall={} insert-prefetched model={model} frame={} bytes={}",
                trace_wall_ms(),
                self.frame,
                self.bytes
            )
        });
        // 帧内插入由 Renderer 在安全点按距离收敛，避免提前踢掉回程近的模型。
        if !self.in_frame {
            self.evict_over_budget(Some(model));
        }
        true
    }

    /// HUD 与体检、打包共用项目直达规则，解析和解码的结果由 Renderer 缓存。
    pub(crate) fn load_ui_image(&self, reference: &str) -> Option<ImageData> {
        let path = self.reader.paths.resolve_direct(reference).ok()?;
        ImageData::decode(&path, &self.reader.paths.read_file(&path).ok()?).ok()
    }

    /// 按世界里的 `Animator.root_motion` 配置收集各模型的基础剪辑平移轨道。
    ///
    /// 只扫描显式写了根运动的实体：根运动是配置项，不缺省对所有模型扫描
    /// （那会把每次启动都拖成整包 GLTF 解析）。三个宿主（CLI / editor / player）
    /// 共用这一份，避免某个宿主漏接而让同一份世界在不同宿主里跑出两种位置。
    pub fn root_motion_library(&mut self, world: &World) -> RootMotionLibrary {
        let mut models = std::collections::BTreeSet::new();
        world.for_each::<Animator>(|key, animator| {
            if RootMotion::parse(&animator.root_motion).is_some() {
                if let Some(model) = world.primary_model(key) {
                    models.insert(model);
                }
            }
        });
        let pending = self.pending_models(models.iter().copied());
        self.import_ordered(&pending, |batch| {
            let mut library = RootMotionLibrary::new();
            for model in models {
                let Ok(Some(mesh)) = batch.get(model) else {
                    continue;
                };
                let Some(animations) = mesh.animations.as_ref() else {
                    continue;
                };
                let set = animations.root_motion_set();
                if !set.is_empty() {
                    library.insert(model.to_owned(), set);
                }
            }
            library
        })
    }

    /// 同步读盘（或 builtin）得到的模型入缓存；非帧内调用按 LRU 立即收敛。
    fn insert_loaded(&mut self, model: String, mesh: Mesh) {
        let bytes = mesh_footprint_bytes(&mesh);
        self.clock += 1;
        let last_used = self.clock;
        let last_frame = self.frame;
        if let Some(old) = self.meshes.insert(
            model.clone(),
            CachedMesh {
                mesh,
                bounds: Default::default(),
                bytes,
                last_used,
                last_frame,
            },
        ) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        self.bytes += bytes;
        if !self.in_frame {
            self.evict_over_budget(Some(&model));
        }
    }

    /// 淘汰最久未用的非固定模型直到回到预算内；`keep` 是本次插入的模型（永远保留），
    /// 固定集合里的当前帧模型也不淘汰。预算比固定集合还小时不强行腾空，宁可短暂
    /// 超预算也不把正在画的模型踢出缓存 —— 预算在帧末 `end_frame` 会再收敛一次。
    fn evict_over_budget(&mut self, keep: Option<&str>) {
        while self.bytes > self.budget_bytes {
            let victim = self
                .meshes
                .iter()
                .filter(|(name, entry)| Some(name.as_str()) != keep && !self.pinned(entry))
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(name, _)| name.clone());
            let Some(victim) = victim else {
                break;
            };
            if let Some(entry) = self.meshes.remove(&victim) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                self.evicted.push(victim);
                self.release.discard(entry.mesh.texture, self.budget_bytes);
            }
        }
    }

    /// 帧内 / 帧末的预算收敛：优先淘汰"最近 `recent_frames` 帧没用过"的模型，
    /// 其中距离 `distance` 最远者先走；保护窗口内的模型只有在前者都淘汰完仍
    /// 超预算时才动，同样按距离远者先走；距离相同再按最久未用（LRU），最后
    /// 用模型名保证完全确定。
    ///
    /// `distance` 是模型到相机的距离（未出现在世界里的模型由调用方给 `INFINITY`）。
    /// 为什么不是纯 LRU：回程时"去程用过、回程还没走到"的分区在 LRU 里很旧，
    /// 但离相机近、马上要用；纯 LRU 会先踢它们，预取再补，来回抖。距离优先
    /// 淘汰的是已经走过、不会再回来的远端分区。
    ///
    /// 固定集合（`pinned`，本帧 `get` 过的模型）与 `keep` 不参与淘汰；预算比
    /// 固定集合还小时允许短暂超预算，由帧末 `end_frame` 清空固定后收敛。
    pub(crate) fn evict_over_budget_with(
        &mut self,
        keep: Option<&str>,
        recent_frames: u64,
        distance: impl Fn(&str) -> f32,
    ) {
        let distance = |name: &str| {
            let value = distance(name);
            if value.is_nan() {
                f32::INFINITY
            } else {
                value
            }
        };
        while self.bytes > self.budget_bytes {
            let frame = self.frame;
            let victim = self
                .meshes
                .iter()
                .filter(|(name, entry)| Some(name.as_str()) != keep && !self.pinned(entry))
                .min_by(|(name_a, a), (name_b, b)| {
                    let a_recent = frame.saturating_sub(a.last_frame) <= recent_frames;
                    let b_recent = frame.saturating_sub(b.last_frame) <= recent_frames;
                    // 旧的（不在保护窗口）先走；同为旧/新时距离远者先走；
                    // 再同则最久未用先走；最后用模型名保证完全确定。
                    a_recent
                        .cmp(&b_recent)
                        .then_with(|| distance(name_b).total_cmp(&distance(name_a)))
                        .then_with(|| a.last_used.cmp(&b.last_used))
                        .then_with(|| name_a.cmp(name_b))
                })
                .map(|(name, _)| name.clone());
            let Some(victim) = victim else {
                break;
            };
            if let Some(entry) = self.meshes.remove(&victim) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                trace(|| {
                    format!(
                        "wall={} evict model={victim} frame={} bytes={}",
                        trace_wall_ms(),
                        self.frame,
                        self.bytes
                    )
                });
                self.evicted.push(victim);
                self.release.discard(entry.mesh.texture, self.budget_bytes);
            }
        }
    }
}

/// 估算一个模型驻留的堆字节数：贴图 RGBA + 顶点 / 索引 / UV / 法线 + 蒙皮 + 形变 + 动画。
///
/// 只用于缓存预算记账，不追求与分配器逐字节一致；`Vec` 的容量与结构体头开销忽略
/// （相对于贴图只有千分之几）。贴图占 S5 模型体积的 99.9%，贴图一进预算，顶点和
/// 动画的误差不会改变淘汰决策的边界。
pub(crate) fn mesh_footprint_bytes(mesh: &Mesh) -> usize {
    let mut bytes = mesh.positions.len() * std::mem::size_of::<[f32; 3]>()
        + mesh.indices.len() * std::mem::size_of::<u32>()
        + mesh.uvs.len() * std::mem::size_of::<[f32; 2]>()
        + mesh.normals.len() * std::mem::size_of::<[f32; 3]>();
    if let Some(texture) = mesh.texture.as_deref() {
        bytes += texture.rgba.len();
    }
    if let Some(skin) = &mesh.skin {
        bytes += skin.joints.len() * std::mem::size_of::<[u16; 4]>()
            + skin.weights.len() * std::mem::size_of::<[f32; 4]>()
            + skin.joint_nodes.len() * std::mem::size_of::<usize>()
            + skin.inverse_bind.len() * std::mem::size_of::<[f32; 16]>();
    }
    if let Some(morph) = &mesh.morph {
        bytes += morph.names.iter().map(String::len).sum::<usize>()
            + morph.defaults.len() * std::mem::size_of::<f32>()
            + morph
                .positions
                .iter()
                .map(|values| values.len() * std::mem::size_of::<[f32; 3]>())
                .sum::<usize>()
            + morph
                .normals
                .iter()
                .map(|values| values.len() * std::mem::size_of::<[f32; 3]>())
                .sum::<usize>();
    }
    if let Some(animations) = &mesh.animations {
        bytes += animations
            .nodes
            .iter()
            .map(|node| node.name.len() + 8 * std::mem::size_of::<f32>())
            .sum::<usize>();
        for clip in &animations.clips {
            bytes += clip.name.len() + clip.sample_table_bytes();
            for channel in clip.channels() {
                bytes += (channel.times.len() + channel.values.len()) * std::mem::size_of::<f32>();
            }
            for weights in &clip.weights {
                bytes += (weights.times.len() + weights.values.len()) * std::mem::size_of::<f32>();
            }
        }
    }
    bytes
}

pub(crate) fn mesh_path_error(err: ReadPathError) -> MeshError {
    match err {
        ReadPathError::Invalid(_) | ReadPathError::GuidRequiresCatalog => {
            MeshError::Unsupported(err.to_string())
        }
        err => MeshError::Missing(err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cached(bytes: usize, last_used: u64) -> CachedMesh {
        CachedMesh {
            mesh: Mesh::new(Vec::new(), Vec::new()),
            bounds: Default::default(),
            bytes,
            last_used,
            last_frame: 0,
        }
    }

    /// 直接摆好缓存条目（绕过读盘）：预算、字节数、逻辑时钟一次设好。
    fn cache_with(entries: &[(&str, usize, u64)], budget: usize) -> MeshCache {
        let mut cache = MeshCache::with_assets(AssetPaths::new(".", SearchPaths::default(), None));
        for (name, bytes, last_used) in entries {
            cache
                .meshes
                .insert((*name).to_owned(), cached(*bytes, *last_used));
            cache.bytes += *bytes;
            cache.clock = cache.clock.max(*last_used);
        }
        cache.budget_bytes = budget;
        cache
    }

    #[test]
    fn evicts_least_recently_used_model_over_budget() {
        let mut cache = cache_with(&[("a", 40, 1), ("b", 40, 2), ("c", 40, 3)], 100);
        cache.evict_over_budget(None);
        assert!(!cache.contains("a"), "最久未用的 a 应先被淘汰");
        assert!(cache.contains("b") && cache.contains("c"));
        assert_eq!(cache.bytes(), 80);
        assert_eq!(cache.drain_evicted(), vec!["a".to_string()]);
        assert!(cache.drain_evicted().is_empty(), "淘汰日志只能被取走一次");
        // 重复收敛（已在预算内）不应再淘汰。
        cache.evict_over_budget(None);
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn repeated_hits_and_prefetch_keep_only_this_frames_models() {
        let mut cache = cache_with(&[("a", 40, 1), ("b", 40, 2), ("c", 40, 3)], 120);
        cache.frame = u64::MAX;
        cache.begin_frame();
        for name in ["b", "a", "b"] {
            assert!(cache.get(name).unwrap().is_some());
        }
        assert!(cache.insert_prefetched("prefetch", Mesh::fullscreen_triangle()));
        cache.set_budget_bytes(1);
        assert_eq!(cache.drain_evicted(), ["c"]);
        cache.end_frame();
        cache.begin_frame();
        assert!(cache.get("prefetch").unwrap().is_some());
        cache.evict_over_budget_with(None, 64, |_| 0.);
        assert_eq!(cache.drain_evicted(), ["a", "b"]);
        assert!(cache.contains("prefetch"));
        cache.end_frame();
        cache.evict_over_budget(None);
        assert_eq!(cache.drain_evicted(), ["prefetch"]);
    }

    #[test]
    fn current_frame_models_are_pinned_against_eviction() {
        // 预算 60 < 本帧固定的 a+c（80）：先淘汰未固定的 b，再因固定保护短暂超预算。
        let mut cache = cache_with(&[("a", 40, 1), ("b", 40, 2), ("c", 40, 3)], 60);
        cache.begin_frame();
        assert!(cache.get("a").unwrap().is_some());
        assert!(cache.get("c").unwrap().is_some());
        cache.evict_over_budget(None);
        // b 最旧且未固定 → 淘汰；a、c 虽在预算边缘也受保护。
        assert!(cache.contains("a") && cache.contains("c"));
        assert!(!cache.contains("b"));
        assert_eq!(cache.bytes(), 80);
        assert_eq!(cache.drain_evicted(), vec!["b".to_string()]);
        // 帧结束后固定集合清空；`end_frame` 本身不做淘汰（Renderer 要用距离收敛）。
        cache.end_frame();
        assert!(!cache.meshes.values().any(|entry| cache.pinned(entry)));
        assert!(cache.contains("a") && cache.contains("c"));
        // 没有距离信息时（全部视为等距）退回 LRU：a 的 last_used 比 c 旧 → 先淘汰 a。
        cache.evict_over_budget_with(None, 0, |_| 0.0);
        assert!(!cache.contains("a"));
        assert!(cache.contains("c"));
        assert_eq!(cache.bytes(), 40);
    }

    #[test]
    fn distance_eviction_prefers_far_old_models_and_protects_recent_ones() {
        // frame=100，保护窗口 10 帧：a、b 是旧条目（last_frame=0），c、d 刚用过。
        // 预算 80（可留 2 个）：旧条目 a(远 500)、b(近 10) 必须先走，即使 c(远 300) 更远。
        let mut cache = cache_with(
            &[("a", 40, 1), ("b", 40, 2), ("c", 40, 3), ("d", 40, 4)],
            80,
        );
        cache.frame = 100;
        cache.meshes.get_mut("a").unwrap().last_frame = 0;
        cache.meshes.get_mut("b").unwrap().last_frame = 0;
        cache.meshes.get_mut("c").unwrap().last_frame = 100;
        cache.meshes.get_mut("d").unwrap().last_frame = 100;
        let dist = |name: &str| match name {
            "a" => 500.0,
            "b" => 10.0,
            "c" => 300.0,
            "d" => 5.0,
            _ => f32::INFINITY,
        };
        cache.evict_over_budget_with(None, 10, dist);
        assert!(!cache.contains("a") && !cache.contains("b"));
        assert!(cache.contains("c") && cache.contains("d"));
        assert_eq!(cache.bytes(), 80);
        assert_eq!(
            cache.drain_evicted(),
            vec!["a".to_string(), "b".to_string()],
            "旧条目里更远的 a 先于 b 被淘汰"
        );
    }

    #[test]
    fn distance_eviction_keeps_recent_near_model_while_old_far_one_goes() {
        // 预算 40：a 旧且远（500），b 刚用过且近（1）。淘汰 a，保护 b。
        let mut cache = cache_with(&[("a", 40, 1), ("b", 40, 2)], 40);
        cache.frame = 100;
        cache.meshes.get_mut("a").unwrap().last_frame = 0;
        cache.meshes.get_mut("b").unwrap().last_frame = 100;
        let dist = |name: &str| if name == "a" { 500.0 } else { 1.0 };
        cache.evict_over_budget_with(None, 10, dist);
        assert!(!cache.contains("a"));
        assert!(cache.contains("b"));
        assert_eq!(cache.bytes(), 40);
    }

    #[test]
    fn distance_eviction_applies_within_recent_window() {
        // 全都刚用过（无旧条目可退）：仍在保护窗口内按距离远者先走，a(500) 先走。
        let mut cache = cache_with(&[("a", 40, 3), ("b", 40, 1), ("c", 40, 2)], 80);
        cache.frame = 100;
        for name in ["a", "b", "c"] {
            cache.meshes.get_mut(name).unwrap().last_frame = 100;
        }
        let dist = |name: &str| match name {
            "a" => 500.0,
            "b" => 10.0,
            "c" => 300.0,
            _ => f32::INFINITY,
        };
        cache.evict_over_budget_with(None, 10, dist);
        assert!(!cache.contains("a"), "保护窗口内距离最远的 a 先走");
        assert!(cache.contains("b") && cache.contains("c"));
    }

    #[test]
    fn distance_tie_falls_back_to_lru_when_everything_is_recent() {
        // 全都刚用过且距离相同（未知模型 = INFINITY）：按最久未用淘汰 b。
        let mut cache = cache_with(&[("a", 40, 3), ("b", 40, 1), ("c", 40, 2)], 80);
        cache.frame = 100;
        for name in ["a", "b", "c"] {
            cache.meshes.get_mut(name).unwrap().last_frame = 100;
        }
        cache.evict_over_budget_with(None, 10, |_| f32::INFINITY);
        assert!(!cache.contains("b"), "等距时按 LRU 淘汰最久未用的 b");
        assert!(cache.contains("a") && cache.contains("c"));
    }

    #[test]
    fn distance_eviction_never_evicts_pinned_models() {
        // 预算 40 < 本帧固定集合 80：宁可超预算也不踢正在画的模型。
        let mut cache = cache_with(&[("a", 40, 1), ("b", 40, 2)], 40);
        cache.begin_frame();
        assert!(cache.get("a").unwrap().is_some());
        assert!(cache.get("b").unwrap().is_some());
        cache.evict_over_budget_with(None, 10, |_| 0.0);
        assert!(cache.contains("a") && cache.contains("b"));
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn frame_insert_defers_eviction_until_renderer_trim() {
        // 帧内插入不立刻 LRU 淘汰（Renderer 用距离收敛）；非帧内插入才立即收敛。
        // 新模型必须真的带来非零 footprint（4 个顶点 = 48 B），否则 bytes 仍停在
        // 预算 40 上，`while bytes > budget` 根本不进入，测试就测不到淘汰分支。
        let mut cache = cache_with(&[("old", 40, 1)], 40);
        cache.begin_frame();
        assert!(cache.insert_prefetched("new", Mesh::new(vec![[0.0; 3]; 4], Vec::new())));
        // 帧内插入先记账、不淘汰：old 还在，也没产生淘汰日志。
        assert!(cache.contains("old") && cache.contains("new"));
        assert!(
            cache.drain_evicted().is_empty(),
            "帧内插入不应触发 LRU 淘汰"
        );
        // 帧末距离收敛：old 不在保护窗口、new 本帧固定，等距时先淘汰 old。
        cache.evict_over_budget_with(None, 0, |_| 0.0);
        assert!(!cache.contains("old"), "旧条目等距离时由 LRU 淘汰");
        assert!(cache.contains("new"));
    }

    #[test]
    fn inserting_over_budget_keeps_the_new_entry_even_if_it_is_oldest() {
        // 预算 120：a+b+c=120 刚好在预算内；插入 d 后 160 超预算。
        // 手工把 d 的 last_used 改回最旧，覆盖"keep 保护刚插入条目"的分支。
        let mut cache = cache_with(&[("a", 40, 1), ("b", 40, 2), ("c", 40, 3)], 120);
        let inserted = cache.insert_prefetched("d", Mesh::new(Vec::new(), Vec::new()));
        assert!(inserted);
        // 空 Mesh footprint 为 0；手工把 d 记账成 40 并设为最旧以覆盖 keep 分支。
        let entry = cache.meshes.get_mut("d").unwrap();
        entry.bytes = 40;
        entry.last_used = 0;
        cache.bytes += 40;
        cache.evict_over_budget(Some("d"));
        assert!(cache.contains("d"), "本次插入的模型必须保留");
        assert!(!cache.contains("a"), "应淘汰最旧的 a");
        assert!(cache.contains("b") && cache.contains("c"));
        assert_eq!(cache.bytes(), 120);
    }

    #[test]
    fn insert_prefetched_discards_duplicate_without_overwriting() {
        let mut cache = cache_with(&[("m", 33, 1)], 100);
        assert!(!cache.insert_prefetched("m", Mesh::new(Vec::new(), Vec::new())));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), 33, "重复预取不应改变记账");
    }

    #[test]
    fn rigid_bounds_follow_the_resident_mesh_without_touching_lru() {
        let mut cache = MeshCache::new(".");
        let triangle = Mesh::fullscreen_triangle();
        let expected = crate::shot::Bounds::from_mesh(&triangle);
        assert!(cache.insert_prefetched("panel", triangle));
        assert!(cache.meshes["panel"].bounds.get().is_none());
        let before = (cache.clock, cache.bytes(), cache.meshes["panel"].last_used);
        assert_eq!(cache.resident_bounds("panel"), expected);
        assert_eq!(cache.meshes["panel"].bounds.get(), Some(&expected));
        assert_eq!(cache.resident_bounds("panel"), expected);
        assert_eq!(
            before,
            (cache.clock, cache.bytes(), cache.meshes["panel"].last_used)
        );
        cache.set_budget_bytes(0);
        assert_eq!(cache.resident_bounds("panel"), None);
        cache.set_budget_bytes(MODEL_CACHE_BUDGET_BYTES);
        let mut moved = Mesh::fullscreen_triangle();
        for p in &mut moved.positions {
            p[0] += 8.;
        }
        let shifted = crate::shot::Bounds::from_mesh(&moved);
        assert_ne!(expected, shifted);
        cache.install("panel", moved);
        assert_eq!(cache.resident_bounds("panel"), shifted);
        cache.install("panel", Mesh::new(Vec::new(), Vec::new()));
        assert_eq!(cache.resident_bounds("panel"), None);
        assert_eq!(cache.meshes["panel"].bounds.get(), Some(&None));
    }

    #[test]
    fn shrinking_budget_trims_lru_and_reports_evictions() {
        let mut cache = cache_with(&[("a", 40, 1), ("b", 40, 2), ("c", 40, 3)], 1_000);
        cache.set_budget_bytes(80);
        assert_eq!(cache.budget_bytes(), 80);
        assert!(cache.bytes() <= 80);
        assert!(!cache.contains("a"));
        assert_eq!(cache.drain_evicted(), vec!["a".to_string()]);
    }

    #[test]
    fn pinned_set_larger_than_budget_does_not_evict_current_frame_models() {
        // 预算比当前帧固定集合还小：宁可短暂超预算，也不踢正在画的模型。
        let mut cache = cache_with(&[("a", 40, 1), ("b", 40, 2)], 40);
        cache.begin_frame();
        assert!(cache.get("a").unwrap().is_some());
        assert!(cache.get("b").unwrap().is_some());
        cache.evict_over_budget(None);
        assert_eq!(cache.len(), 2);
        assert!(cache.meshes.values().all(|entry| cache.pinned(entry)));
        assert_eq!(cache.bytes(), 80);
    }

    #[test]
    fn footprint_counts_texture_vertices_and_animation() {
        let mut mesh = Mesh::new(vec![[0.0; 3]; 4], vec![0, 1, 2, 2, 3, 0]);
        mesh.uvs = vec![[0.0; 2]; 4];
        mesh.normals = vec![[0.0; 3]; 4];
        let bare = mesh_footprint_bytes(&mesh);
        assert_eq!(bare, 4 * 12 + 6 * 4 + 4 * 8 + 4 * 12);
        mesh.texture = Some(std::sync::Arc::new(crate::TextureData {
            width: 2,
            height: 2,
            rgba: vec![255; 16],
        }));
        assert_eq!(mesh_footprint_bytes(&mesh), bare + 16);
    }
}
