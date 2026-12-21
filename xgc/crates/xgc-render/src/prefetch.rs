//! 模型预取：后台线程池按"离相机最近且尚未驻留"的模型提前读盘、解码并上传 GPU。
//!
//! 为什么要有它：有界缓存（见 `assets.rs`）把 2 GiB 场景的常驻内存压到 512 MiB
//! 后，回访分区需要重新读盘 + PNG 解码（S5 实测约 15 ms），若放在首个可见帧同步做，
//! 流式遍历仍会每 14 步卡一次。预取把这份工作挪到后台线程，主线程在模型真正可见
//! 时（多数已就绪）直接命中缓存；没赶上时照旧同步读盘，语义与无预取一致。
//!
//! 为什么最终是 1 个 worker（2026-12-18 02:30 定稿）：S5 每 14 步（约 25 ms）就有一个
//! 新分区首次可见，单个任务（读盘 + 解码 + 2048² 贴图上传）约 19–23 ms；并发 worker
//! 会把解码/上传抖动带进 1.8 ms/帧 的主循环。同机实测：3 worker 诊断 37 步 >4 ms /
//! p99 4.033 ms；2 worker 5 轮 p99 4.02–4.38 ms、>4 ms 38–59 步（仅诊断轮 3.712/28）；
//! 1 worker 5 轮里 4 轮 p99 3.47–3.65 ms、>4 ms 16–22 步（首轮 r1 4.227 ms / 45 步未达：
//! 单 worker 在一段分区连续落后时 12 个 first_use 各等 4.3–13.4 ms）。单 worker 的
//! 中位与达标率最好，故保留 1；残余抖动与未达轮次见 report.md 与 CUTOVER。
//!
//! 2026-12-18 04:xx 稳定化（task-16）：worker 仍只有 1 个，但把「在飞上限」与 worker
//! 数拆开（`PREFETCH_DEPTH = 2`）：worker 做完当前单后立刻做队列里的下一单，不等主线程
//! 帧末补单（trace 实测 done→补单空档 0.5–4 ms/分区）；配合 `TextureData::from_png`
//! 的 RGBA8 零拷贝（单次读盘+解码约省 2.5–3.5 ms），把预取周期压到 14 步≈20 ms 提前量
//! 以内。同时在飞仍有 1 个解码/上传串行、最多多 1 个已就绪模型（≈17 MiB + 16 MiB 显存），
//! 常驻占用仍有界。
//!
//! 约束：
//! - 预取半径 `PREFETCH_RADIUS`：只预取相机附近的未驻留模型，不预取远处或 builtin；
//!   半径 96 = 6 个 S5 分区间距，够 worker 池提前 3–4 个分区排产；
//! - 预取结果只是缓存项：CPU 侧 `insert_prefetched` 发现已驻留就丢弃；GPU 侧
//!   `insert_prepared` 不覆盖已有条目；淘汰 / 生命周期仍由 `MeshCache` + Renderer 负责；
//! - worker 用 `Arc<Device>` / `Arc<Queue>` 在后台建贴图与缓冲（wgpu 句柄是
//!   `Send + Sync`），回传已建好的资源，主线程不做 GPU 上传；
//! - 预取只在第 1 帧渲染完成（管线创建、首帧上传都做完）后才启动，避免和首帧
//!   争 wgpu 锁 / CPU 把首帧 27 ms 拖成 100+ ms；此后帧末 `fill_prefetch` 按
//!   `PREFETCH_DEPTH` 补满队列（1 个在解码/上传 + 至多 1 个排队/待取回）；
//! - worker 线程随 `ModelPrefetch` 的 `Drop` 退出（丢 sender → `recv` 返回 `Err`
//!   → 线程结束并 join），不会泄漏后台线程。

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use xgc_asset::AssetPaths;
use xgc_base::EntityKey;
use xgc_world::{GlobalTransform, LodGroup, MeshRenderer, World};

use super::assets::{mesh_path_error, MeshCache};
use super::glb::{load_model, MeshError};
use super::gpu_mesh::{build_gpu_mesh, GpuMesh};
use super::mesh::Mesh;
use super::texture_bind::TextureBinding;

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

/// 预取 worker 数量：始终 1 个后台线程串行完成「读盘 + 解码 + GPU 上传」，不并发上传。
pub(crate) const PREFETCH_WORKERS: usize = 1;

/// 在飞（排队 + 解码/上传中 + 待取回）模型上限，与 worker 数解耦。
///
/// 1 个 worker 时多出的 1 个名额让 worker 做完当前模型后立刻从队列取下一单，不必等
/// 主线程帧末 `fill_prefetch` 补单（trace 实测 done→补单交接空档 0.5–4 ms，每分区
/// 一次；S5 14 步≈20 ms 的提前量里这是最直接的纯调度损失）。同时仍只有 1 个解码/
/// 上传在跑，内存上界只多 1 个已就绪模型（≈17 MiB + 16 MiB 显存）。
pub(crate) const PREFETCH_DEPTH: usize = 2;

/// 只预取相机 `PREFETCH_RADIUS` 米内的未驻留模型。
///
/// S5 分区中心间距 16、可见半径约 5.7：96 = 6 个分区间距，保证去程/回程的下一
/// 分区都在候选半径内（1 个 worker 串行处理，在飞上限由 `PREFETCH_DEPTH` 限制），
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
    tx: Vec<Sender<PrefetchJob>>,
    rx: Receiver<PrefetchOutcome>,
    workers: Vec<JoinHandle<()>>,
    next_worker: usize,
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
            tx: Vec::new(),
            rx,
            workers: Vec::new(),
            next_worker: 0,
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
        self.ensure_workers();
        if self.tx.is_empty() {
            return false;
        }
        let index = self.next_worker % self.tx.len();
        self.next_worker = self.next_worker.wrapping_add(1);
        if self.tx[index]
            .send(PrefetchJob {
                model: model.clone(),
                assets,
                gpu,
            })
            .is_err()
        {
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

    fn ensure_workers(&mut self) {
        if !self.workers.is_empty() {
            return;
        }
        // 结果通道在构造时已建好；worker 线程各自一条任务队列（避免锁），结果共用 rx。
        let (result_tx, result_rx) = mpsc::channel::<PrefetchOutcome>();
        self.rx = result_rx;
        for index in 0..PREFETCH_WORKERS {
            let (job_tx, job_rx) = mpsc::channel::<PrefetchJob>();
            let result_tx = result_tx.clone();
            self.tx.push(job_tx);
            self.workers.push(
                std::thread::Builder::new()
                    .name(format!("xgc-prefetch-{index}"))
                    .spawn(move || worker_loop(job_rx, result_tx))
                    .expect("xgc 预取线程创建失败"),
            );
        }
    }

    fn drop_workers(&mut self) {
        self.tx.clear();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
        // worker 退出只使尚未完成的任务失效；已收到的成功结果仍可直接消费。
        self.inflight
            .retain(|model| self.completed.iter().any(|outcome| outcome.model == *model));
    }
}

impl Drop for ModelPrefetch {
    fn drop(&mut self) {
        // 丢 sender 让 worker 的 recv 返回 Err 后退出；再 join，保证线程不泄漏。
        self.tx.clear();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn worker_loop(jobs: Receiver<PrefetchJob>, results: Sender<PrefetchOutcome>) {
    while let Ok(job) = jobs.recv() {
        let result = prefetch_model(&job);
        if results
            .send(PrefetchOutcome {
                model: job.model,
                result,
            })
            .is_err()
        {
            break;
        }
    }
}

/// 在后台线程上完成一条模型的全部加载：路径解析 → GLB 读盘 + PNG 解码 → GPU 上传。
///
/// 与主线程同步路径 `MeshCache::get` + `GpuMeshCache::upload` 走同一份
/// `load_model` / `build_gpu_mesh`，所以预取与非预取的贴图、顶点与绑定组逐字节同源。
fn prefetch_model(job: &PrefetchJob) -> Result<PrefetchedModel, MeshError> {
    let begin = trace_enabled().then(Instant::now);
    let path = match job.assets.resolve(&job.model) {
        Ok(path) => path,
        Err(err) => return Err(mesh_path_error(err)),
    };
    let mesh = load_model(&path)?;
    let loaded = begin.map(|begin| begin.elapsed());
    let gpu = build_gpu_mesh(&job.gpu.device, &job.gpu.queue, &mesh, &job.gpu.textures);
    if let (Some(begin), Some(loaded)) = (begin, loaded) {
        let uploaded = begin.elapsed();
        trace(|| {
            format!(
                "wall={} done model={} load_ms={:.2} gpu_ms={:.2}",
                trace_wall_ms(),
                job.model,
                loaded.as_secs_f64() * 1_000.0,
                (uploaded - loaded).as_secs_f64() * 1_000.0
            )
        });
    }
    Ok(PrefetchedModel { mesh, gpu })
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
