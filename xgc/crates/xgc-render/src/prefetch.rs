//! 只在首帧渲染结束后预取附近尚未驻留的模型。单独的读盘线程可在前一个
//! 模型解码、上传时读取下一份。两份输入通过零容量通道交接，不堆积原始文件。
//! 上传始终串行，避免多个后台线程同时争用 wgpu（S5 实测见验收记录）。
//!
//! 主线程按原顺序接收，已驻留的结果不覆盖。首次可见时等待同名任务，
//! 失败则交回同步入口报告，不能用空帧或替代纹理掩盖超时。回收和 GPU 缓存
//! 淘汰统一由 MeshCache 和 Renderer 管理。

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use xgc_asset::AssetPaths;
use xgc_base::EntityKey;
use xgc_world::{GlobalTransform, LodGroup, MeshRenderer, World};

use super::assets::{mesh_path_error, MeshCache};
use super::glb::{MeshError, ModelSource};
use super::gpu_mesh::{build_gpu_mesh, GpuMesh};
use super::mesh::Mesh;
use super::texture_bind::TextureBinding;

mod pipeline;
use pipeline::Pipeline;

#[cfg(test)]
mod tests;

/// 预取诊断跟踪开关：仅在 `XGC_S5_PREFETCH_TRACE` 置位时向 stderr 打事件行，用来
/// 区分"worker 落后 / 结果被淘汰 / 同步兜底"和"worker 上传与主线程争用"。
/// 正式测量不设该环境变量，判定只做一次，零输出、无额外分配。
pub(crate) fn trace_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("XGC_S5_PREFETCH_TRACE").is_some())
}

/// 打印一条预取诊断事件（毫秒时间戳为 UNIX 纪元，便于与主线程日志/帧表对齐）。
pub(crate) fn trace(message: impl FnOnce() -> String) {
    if trace_enabled() {
        eprintln!("[prefetch] {}", message());
    }
}

pub(crate) fn trace_wall_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0)
}

/// 在飞总数包含排队、读盘、解码上传和已完成但尚未交付的模型。两级各有一份
/// 工作时仍允许排两单，首个可见帧等待期间读盘不必等主线程补单。
pub(crate) const PREFETCH_DEPTH: usize = 4;

/// 只预取相机 `PREFETCH_RADIUS` 米内的未驻留模型。
///
/// S5 分区中心间距 16、可见半径约 5.7：96 = 6 个分区间距，保证去程/回程的下一
/// 分区都在候选半径内（在飞上限由 `PREFETCH_DEPTH` 限制），
/// 又不会把远处模型提前拉进来挤占 512 MiB 预算（31 个模型）。
pub(crate) const PREFETCH_RADIUS: f32 = 96.0;

/// 预取失败后的冷却时间：坏资产不每帧重试；真正可见时仍走同步 `get` 按原路径
/// 报错，这里只防止后台反复空转。
const PREFETCH_FAILURE_COOLDOWN: Duration = Duration::from_secs(5);

/// 预取 worker 在后台线程上建 GPU 资源所需的共享句柄。
#[derive(Clone)]
pub(crate) struct PrefetchGpu {
    pub(crate) device: Arc<wgpu::Device>,
    pub(crate) queue: Arc<wgpu::Queue>,
    pub(crate) textures: TextureBinding,
}

struct PrefetchJob {
    model: String,
    assets: AssetPaths,
    gpu: PrefetchGpu,
}

/// 预取完成、尚未挂进缓存的一条模型（CPU + GPU 资源都已就绪）。
pub(crate) struct PrefetchedModel {
    pub(crate) mesh: Mesh,
    pub(crate) gpu: GpuMesh,
}

pub(crate) struct PrefetchOutcome {
    pub(crate) model: String,
    pub(crate) result: Result<PrefetchedModel, MeshError>,
}

/// 后台模型预取池。`inflight` 记录已发出未取回的模型名；`completed` 是
/// `wait_for` 期间先取到、但不是目标模型的成功结果（等下一次 `try_take` 收走）；
/// `failed` 记录最近失败的模型，冷却期内不再作为候选。
pub(crate) struct ModelPrefetch {
    pipeline: Option<Pipeline<PrefetchJob>>,
    rx: Receiver<PrefetchOutcome>,
    inflight: HashSet<String>,
    completed: VecDeque<PrefetchOutcome>,
    failed: HashMap<String, Instant>,
}

impl ModelPrefetch {
    pub(crate) fn new() -> Self {
        // 结果通道在构造时建好；worker 线程首次真正预取时才拉起
        // （没有模型可预取的场景不付线程开销）。
        let (_tx, rx) = mpsc::channel();
        Self {
            pipeline: None,
            rx,
            inflight: HashSet::new(),
            completed: VecDeque::new(),
            failed: HashMap::new(),
        }
    }

    pub(crate) fn is_inflight(&self, model: &str) -> bool {
        self.inflight.contains(model)
    }

    /// 当前在飞的模型数；达到 [`PREFETCH_DEPTH`] 时不再排新任务。
    pub(crate) fn inflight_len(&self) -> usize {
        self.inflight.len()
    }

    /// 该模型是否处于失败冷却期（后台不再重试；真正可见时仍走同步加载）。
    pub(crate) fn failed_recently(&self, model: &str) -> bool {
        self.failed
            .get(model)
            .is_some_and(|at| at.elapsed() < PREFETCH_FAILURE_COOLDOWN)
    }

    /// 发起一次预取；在飞已满或模型已在飞时返回 `false`。
    pub(crate) fn start(&mut self, model: String, assets: AssetPaths, gpu: PrefetchGpu) -> bool {
        if self.inflight.len() >= PREFETCH_DEPTH
            || self.inflight.contains(&model)
            || self.failed_recently(&model)
        {
            return false;
        }
        if self.pipeline.is_none() {
            let (tx, rx) = mpsc::channel();
            let Ok(pipeline) = Pipeline::spawn(read_source, upload_model, tx) else {
                // 线程资源不足时让可见项按需加载，不能留下无人消费的在飞记录。
                return false;
            };
            self.rx = rx;
            self.pipeline = Some(pipeline);
        }
        let job = PrefetchJob {
            model: model.clone(),
            assets,
            gpu,
        };
        if !self.pipeline.as_ref().unwrap().send(job) {
            self.drop_workers();
            return false;
        }
        trace(|| format!("wall={} start model={model}", trace_wall_ms()));
        self.inflight.insert(model);
        true
    }

    /// 非阻塞取回一个已完成的成功结果（有就返回；空则 `None`）。
    ///
    /// 失败结果在这里记账（冷却）后丢弃，不返回给调用方 —— 真正可见时同步
    /// `get` 会按原路径报错，预取失败本身不是错误。
    pub(crate) fn try_take(&mut self) -> Option<PrefetchOutcome> {
        if let Some(outcome) = self.completed.pop_front() {
            return Some(self.finish(outcome));
        }
        loop {
            match self.rx.try_recv() {
                Ok(outcome) => {
                    let outcome = self.finish(outcome);
                    if outcome.result.is_ok() {
                        trace(|| format!("wall={} take model={}", trace_wall_ms(), outcome.model));
                        return Some(outcome);
                    }
                    trace(|| {
                        format!(
                            "wall={} take-failed model={}",
                            trace_wall_ms(),
                            outcome.model
                        )
                    });
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    // worker 全部退出：清掉状态，下次 `start` 重新拉起线程。
                    self.drop_workers();
                    return None;
                }
            }
        }
    }

    /// 等指定模型（当前在飞或已提前完成）的预取结果；模型真正可见而预取还没
    /// 赶上时用。
    ///
    /// 只在该模型在飞 / 已在本池完成时阻塞 `recv`；否则立即返回 `None`（调用方
    /// 走同步加载）。等待期间先到的其它模型结果成功则放进 `completed` 供后续
    /// `try_take` 取走，失败则直接记账丢弃。
    pub(crate) fn wait_for(&mut self, model: &str) -> Option<PrefetchOutcome> {
        let wait_begin = trace_enabled().then(Instant::now);
        trace(|| format!("wall={} wait-begin model={model}", trace_wall_ms()));
        if let Some(index) = self
            .completed
            .iter()
            .position(|outcome| outcome.model == model)
        {
            let outcome = self.completed.remove(index)?;
            trace(|| format!("wall={} wait-hit-completed model={model}", trace_wall_ms()));
            return Some(self.finish(outcome));
        }
        if !self.inflight.contains(model) {
            trace(|| format!("wall={} wait-miss model={model}", trace_wall_ms()));
            return None;
        }
        loop {
            match self.rx.recv() {
                Ok(outcome) => {
                    if outcome.model == model {
                        if let Some(wait_begin) = wait_begin {
                            trace(|| {
                                format!(
                                    "wall={} wait-done model={model} blocked_ms={:.2}",
                                    trace_wall_ms(),
                                    wait_begin.elapsed().as_secs_f64() * 1_000.0
                                )
                            });
                        }
                        return Some(self.finish(outcome));
                    }
                    trace(|| {
                        format!(
                            "wall={} wait-other model={} for={model}",
                            trace_wall_ms(),
                            outcome.model
                        )
                    });
                    if outcome.result.is_ok() {
                        // 等待第二个模型时先取到了第一个的结果，它仍占在飞名额。
                        // 否则同帧又需要第一个时会误走同步加载，重复解码及上传。
                        self.completed.push_back(outcome);
                    } else {
                        self.finish(outcome);
                    }
                }
                Err(_) => {
                    trace(|| format!("wall={} wait-failed model={model}", trace_wall_ms()));
                    self.drop_workers();
                    return None;
                }
            }
        }
    }

    /// 结果交给调用方或失败丢弃时才出账；`completed` 中待消费的结果仍占在飞名额。
    fn finish(&mut self, outcome: PrefetchOutcome) -> PrefetchOutcome {
        self.inflight.remove(&outcome.model);
        self.note_failure(&outcome);
        outcome
    }

    fn note_failure(&mut self, outcome: &PrefetchOutcome) {
        if outcome.result.is_err() {
            self.failed.insert(outcome.model.clone(), Instant::now());
        } else {
            self.failed.remove(&outcome.model);
        }
        // 顺手清掉过期的失败记录，避免长时间运行的场景里只增不减。
        self.failed
            .retain(|_, at| at.elapsed() < PREFETCH_FAILURE_COOLDOWN);
    }

    fn drop_workers(&mut self) {
        self.pipeline = None;
        // worker 退出只使尚未完成的任务失效；已收到的成功结果仍可直接消费。
        self.inflight
            .retain(|model| self.completed.iter().any(|outcome| outcome.model == *model));
    }
}

struct ModelRead {
    model: String,
    gpu: PrefetchGpu,
    source: Result<ModelSource, MeshError>,
    io: Option<Duration>,
}

fn read_source(job: PrefetchJob) -> ModelRead {
    let begin = trace_enabled().then(Instant::now);
    let source = job
        .assets
        .resolve(&job.model)
        .map_err(mesh_path_error)
        .and_then(|path| ModelSource::read(&path));
    ModelRead {
        model: job.model,
        gpu: job.gpu,
        source,
        io: begin.map(|t| t.elapsed()),
    }
}

fn upload_model(job: ModelRead) -> PrefetchOutcome {
    let result = job.source.and_then(|source| {
        let begin = trace_enabled().then(Instant::now);
        let mesh = source.decode()?;
        let decoded = begin.map(|t| t.elapsed());
        let gpu = build_gpu_mesh(&job.gpu.device, &job.gpu.queue, &mesh, &job.gpu.textures);
        if let (Some(io), Some(begin), Some(decoded)) = (job.io, begin, decoded) {
            let uploaded = begin.elapsed() - decoded;
            trace(|| {
                format!(
                    "wall={} done model={} io_ms={:.2} decode_ms={:.2} gpu_ms={:.2}",
                    trace_wall_ms(),
                    job.model,
                    io.as_secs_f64() * 1_000.0,
                    decoded.as_secs_f64() * 1_000.0,
                    uploaded.as_secs_f64() * 1_000.0
                )
            });
        }
        Ok(PrefetchedModel { mesh, gpu })
    });
    PrefetchOutcome {
        model: job.model,
        result,
    }
}

/// 选出"离相机最近、值得预取"的未驻留模型：距离 ≤ `radius`，跳过已驻留、正在
/// 预取、失败冷却中与 builtin 模型。
///
/// 候选集合与绘制候选一致：`MeshRenderer` 实体 + 只挂 `LodGroup` 的实体；模型取
/// 当前距离下的 LOD 选择，尚未进入任何 LOD 距离时退回首个非空级（靠近后最先
/// 显示的模型）——预取发生在这之前。
pub(crate) fn nearest_unloaded_model(
    world: &World,
    eye: [f32; 3],
    lod_bias: f32,
    radius: f32,
    cache: &MeshCache,
    prefetch: &ModelPrefetch,
) -> Option<String> {
    let mut best: Option<(f32, String)> = None;
    world.for_each::<MeshRenderer>(|key, _| {
        consider_candidate(
            world, key, eye, lod_bias, radius, cache, prefetch, &mut best,
        );
    });
    world.for_each::<LodGroup>(|key, _| {
        if world.get::<MeshRenderer>(key).is_some() {
            return;
        }
        consider_candidate(
            world, key, eye, lod_bias, radius, cache, prefetch, &mut best,
        );
    });
    best.map(|(_, model)| model)
}

/// 世界内每个模型到相机的最近距离（`model -> distance`），供 Renderer 的
/// 距离优先淘汰使用；不在世界里的模型由调用方按 `INFINITY` 处理。
///
/// 与 `nearest_unloaded_model` 同一套候选：`MeshRenderer` 实体 + 只挂 `LodGroup`
/// 的实体；当前 LOD 选中的模型与首个非空 LOD 的模型都记距离（见下方注释）。
pub(crate) fn model_distances(world: &World, eye: [f32; 3], lod_bias: f32) -> HashMap<String, f32> {
    let mut distances = HashMap::new();
    let record = |key: EntityKey, distances: &mut HashMap<String, f32>| {
        let Some(transform) = world.get::<GlobalTransform>(key) else {
            return;
        };
        let position = transform.position;
        let dx = position[0] - eye[0];
        let dy = position[1] - eye[1];
        let dz = position[2] - eye[2];
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
        let distance = if distance.is_finite() {
            distance
        } else {
            f32::INFINITY
        };
        // 当前 LOD 选中的模型与"靠近后最先显示的模型"都记距离：前者保护正在
        // 用的 LOD，后者保护预取目标（预取发生在实体进入可见距离之前，此时
        // `model_at_distance` 还返回 `None`）。
        let current = world.model_at_distance(key, || distance, lod_bias);
        let primary = world.primary_model(key);
        for model in [current, primary].into_iter().flatten() {
            if model.starts_with("builtin://") {
                continue;
            }
            distances
                .entry(model.to_owned())
                .and_modify(|nearest| {
                    if distance < *nearest {
                        *nearest = distance;
                    }
                })
                .or_insert(distance);
        }
    };
    world.for_each::<MeshRenderer>(|key, _| record(key, &mut distances));
    world.for_each::<LodGroup>(|key, _| {
        if world.get::<MeshRenderer>(key).is_some() {
            return;
        }
        record(key, &mut distances);
    });
    distances
}

#[allow(clippy::too_many_arguments)]
fn consider_candidate(
    world: &World,
    key: EntityKey,
    eye: [f32; 3],
    lod_bias: f32,
    radius: f32,
    cache: &MeshCache,
    prefetch: &ModelPrefetch,
    best: &mut Option<(f32, String)>,
) {
    let Some(transform) = world.get::<GlobalTransform>(key) else {
        return;
    };
    let position = transform.position;
    let dx = position[0] - eye[0];
    let dy = position[1] - eye[1];
    let dz = position[2] - eye[2];
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    if !distance.is_finite() || distance > radius {
        return;
    }
    // `model_at_distance` 只在实体进入某个 LOD 距离内才返回模型；预取恰好在
    // "还没进可见距离"时提前加载，所以门限外退回首个非空 LOD（它靠近后最先
    // 显示的模型）。少了这个回退，预取半径内恒为空：S5 模型距相机 15–96 m、
    // LOD 可见半径 7 m，预取从未启动。
    let Some(model) = world
        .model_at_distance(key, || distance, lod_bias)
        .or_else(|| world.primary_model(key))
    else {
        return;
    };
    if model.starts_with("builtin://")
        || cache.contains(model)
        || prefetch.is_inflight(model)
        || prefetch.failed_recently(model)
    {
        return;
    }
    if best.as_ref().is_none_or(|(nearest, _)| distance < *nearest) {
        *best = Some((distance, model.to_owned()));
    }
}
