//! 游戏启动时读盘和解码可与设备创建重叠，后续在帧末补单。单独的读盘线程可在前一个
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

use xgc_base::EntityKey;
use xgc_world::{GlobalTransform, LodGroup, MeshRenderer, World};

use super::assets::{mesh_path_error, MeshCache, ModelReader};
use super::glb::{MeshError, ModelSource};
use super::gpu_mesh::{build_gpu_mesh, GpuMesh};
use super::mesh::Mesh;
use super::texture_bind::TextureBinding;

mod pipeline;
mod wait;
use pipeline::Pipeline;
pub use wait::PrefetchWait;
use wait::Stages;

#[cfg(test)]
mod approach;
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
pub(crate) struct PrefetchGpu {
    pub(crate) device: Arc<wgpu::Device>,
    pub(crate) queue: Arc<wgpu::Queue>,
    pub(crate) textures: TextureBinding,
}

struct PrefetchJob {
    model: String,
    reader: ModelReader,
}

/// 预取完成、尚未挂进缓存的一条模型（CPU + GPU 资源都已就绪）。
pub(crate) struct PrefetchedModel {
    pub(crate) mesh: Mesh,
    pub(crate) gpu: GpuMesh,
}

pub(crate) struct PrefetchOutcome {
    stages: Stages,
    pub(crate) model: String,
    pub(crate) result: Result<PrefetchedModel, MeshError>,
}

/// 后台模型预取池。`inflight` 记录已发出未取回的模型名；`completed` 是
/// `wait_for` 期间先取到、但不是目标模型的成功结果（等下一次 `try_take` 收走）；
/// `failed` 记录最近失败的模型，冷却期内不再作为候选。
pub(crate) struct ModelPrefetch {
    // 每代流水线只交一次设备。先断开设备通道再 join，否则创窗失败时上传线程
    // 可能还在等第一个设备。手动重启走 drop_workers，同样保持这个顺序。
    device: Option<mpsc::Sender<PrefetchGpu>>,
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
            device: None,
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
    pub(crate) fn start(&mut self, model: String, reader: ModelReader) -> bool {
        if self.inflight.len() >= PREFETCH_DEPTH
            || self.inflight.contains(&model)
            || self.failed_recently(&model)
        {
            return false;
        }
        if self.pipeline.is_none() {
            let (tx, rx) = mpsc::channel();
            let (device, ready) = mpsc::channel();
            let mut gpu = None;
            let upload = move |job| upload_model(job, &mut gpu, &ready);
            let Ok(pipeline) = Pipeline::spawn(read_source, upload, tx) else {
                // 线程资源不足时让可见项按需加载，不能留下无人消费的在飞记录。
                return false;
            };
            self.rx = rx;
            self.device = Some(device);
            self.pipeline = Some(pipeline);
        }
        let job = PrefetchJob {
            model: model.clone(),
            reader,
        };
        if !self.pipeline.as_ref().unwrap().send(job) {
            self.drop_workers();
            return false;
        }
        trace(|| format!("wall={} start model={model}", trace_wall_ms()));
        self.inflight.insert(model);
        true
    }

    /// 只在流水线新建或重启后交接。设备可能晚于第一份模型到达。
    pub(crate) fn bind_gpu(&mut self, handles: impl FnOnce() -> PrefetchGpu) {
        if let Some(device) = self.device.take() {
            if device.send(handles()).is_err() {
                self.drop_workers();
            }
        }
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
    }

    /// 冷却到期也会产生新候选。没有新任务完成时，静止的世界也要能重新扫描。
    pub(crate) fn expire_failures(&mut self) -> bool {
        let before = self.failed.len();
        self.failed
            .retain(|_, at| at.elapsed() < PREFETCH_FAILURE_COOLDOWN);
        self.failed.len() < before
    }

    pub(crate) fn jobs(&self) -> impl Iterator<Item = (&str, bool)> {
        self.inflight.iter().map(|m| (m.as_str(), false)).chain(
            self.failed
                .keys()
                .filter(|m| self.failed_recently(m))
                .map(|m| (m.as_str(), true)),
        )
    }

    pub(crate) fn retry(&mut self) {
        self.failed.clear();
    }

    fn drop_workers(&mut self) {
        self.device = None;
        self.pipeline = None;
        // worker 退出只使尚未完成的任务失效；已收到的成功结果仍可直接消费。
        self.inflight
            .retain(|model| self.completed.iter().any(|outcome| outcome.model == *model));
    }
}

struct ModelRead {
    job: PrefetchJob,
    source: Result<ModelSource, MeshError>,
    read: std::ops::Range<Instant>,
}

fn read_source(job: PrefetchJob) -> ModelRead {
    let begin = Instant::now();
    let source = job
        .reader
        .paths
        .resolve(&job.model)
        .map_err(mesh_path_error)
        .and_then(|path| ModelSource::read(&job.reader.paths, &path));
    ModelRead {
        job,
        source,
        read: begin..Instant::now(),
    }
}

fn upload_model(
    input: ModelRead,
    gpu: &mut Option<PrefetchGpu>,
    ready: &Receiver<PrefetchGpu>,
) -> PrefetchOutcome {
    let ModelRead { job, source, read } = input;
    let mut stages = Stages {
        read,
        decode: None,
        upload: None,
    };
    let result = source.and_then(|source| {
        let begin = Instant::now();
        let mesh = job.reader.decode(&job.model, source);
        let decoded = Instant::now();
        stages.decode = Some(begin..decoded);
        let mesh = mesh?;
        // 解码也先做。拿不到设备时只占用一份解码结果和读线程手中的下一份输入。
        if gpu.is_none() {
            *gpu = ready.recv().ok();
        }
        let handles = gpu
            .as_ref()
            .ok_or_else(|| MeshError::Io("渲染器已关闭".into()))?;
        let upload_start = Instant::now();
        let gpu = build_gpu_mesh(&handles.device, &handles.queue, &mesh, &handles.textures);
        let uploaded = Instant::now();
        stages.upload = Some(upload_start..uploaded);
        trace(|| {
            format!(
                "wall={} done model={} io_ms={:.2} decode_ms={:.2} gpu_ms={:.2}",
                trace_wall_ms(),
                job.model,
                (stages.read.end - stages.read.start).as_secs_f64() * 1_000.0,
                (decoded - begin).as_secs_f64() * 1_000.0,
                (uploaded - upload_start).as_secs_f64() * 1_000.0,
            )
        });
        Ok(PrefetchedModel { mesh, gpu })
    });
    PrefetchOutcome {
        stages,
        model: job.model,
        result,
    }
}

/// 预取与淘汰只看同一批模型，双组件实体只访问一次。半径过滤放在选级之前，
/// 避免每帧为远处的候选查找、遍历整份层级表。
fn for_each_model(
    world: &World,
    eye: [f32; 3],
    lod_bias: f32,
    radius: f32,
    mut visit: impl FnMut(&str, f32),
) {
    let mut record = |key: EntityKey| {
        let Some(transform) = world.get::<GlobalTransform>(key) else {
            return;
        };
        let [x, y, z] = transform.position;
        let dx = x - eye[0];
        let dy = y - eye[1];
        let dz = z - eye[2];
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
        let distance = if distance.is_finite() {
            distance
        } else {
            f32::INFINITY
        };
        if distance > radius {
            return;
        }
        for model in world.models_for_approach(key, distance, lod_bias) {
            if !model.starts_with("builtin://") {
                visit(model, distance);
            }
        }
    };
    world.for_each::<MeshRenderer>(|key, _| record(key));
    world.for_each::<LodGroup>(|key, _| {
        if world.get::<MeshRenderer>(key).is_none() {
            record(key);
        }
    });
}

/// 距离相同保留先遇到的候选，因此同一实体先保证当前级，再加载临近级。
pub(crate) fn nearest_unloaded_model(
    world: &World,
    eye: [f32; 3],
    lod_bias: f32,
    radius: f32,
    cache: &MeshCache,
    prefetch: &ModelPrefetch,
) -> Option<String> {
    let mut best: Option<(f32, String)> = None;
    for_each_model(world, eye, lod_bias, radius, |model, distance| {
        if best.as_ref().is_none_or(|(nearest, _)| distance < *nearest)
            && !cache.contains(model)
            && !prefetch.is_inflight(model)
            && !prefetch.failed_recently(model)
        {
            best = Some((distance, model.to_owned()));
        }
    });
    best.map(|(_, model)| model)
}

/// 当前级与即将显示的一级都要计入淘汰距离，避免刚预取的模型被当成无引用。
pub(crate) fn model_distances(world: &World, eye: [f32; 3], lod_bias: f32) -> HashMap<String, f32> {
    let mut distances = HashMap::<String, f32>::new();
    for_each_model(world, eye, lod_bias, f32::INFINITY, |model, distance| {
        distances
            .entry(model.to_owned())
            .and_modify(|nearest| *nearest = nearest.min(distance))
            .or_insert(distance);
    });
    distances
}
