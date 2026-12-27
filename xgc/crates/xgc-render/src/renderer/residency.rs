//! 模型预取、入缓存和预算淘汰都在帧边界处理。可见项必须在合成颜色前等齐。

use super::{DrawList, GpuContext, LodGroup, MeshRenderer, Renderer, World};
use crate::prefetch::{
    model_distances, nearest_unloaded_model, PrefetchGpu, PrefetchOutcome, PREFETCH_DEPTH,
    PREFETCH_RADIUS,
};

#[derive(Clone, Copy, PartialEq)]
struct ScanKey {
    eye: [f32; 3],
    lod_bias: f32,
    cache_len: usize,
    inflight: usize,
}

/// 仅记住上次确实没有候选的扫描。静止相机下物体也能靠近或换模型，
/// 实体数不变不能证明候选不变。原型版本与静态绘制缓存同源，跨帧复用容量。
#[derive(Default)]
pub(super) struct PrefetchScan {
    key: Option<ScanKey>,
    versions: Vec<u64>,
}

impl PrefetchScan {
    fn versions(world: &World) -> impl Iterator<Item = u64> + '_ {
        world
            .archetype_versions::<MeshRenderer>()
            .chain(world.archetype_versions::<LodGroup>())
    }

    fn matches(&self, key: ScanKey, world: &World) -> bool {
        self.key == Some(key) && Self::versions(world).eq(self.versions.iter().copied())
    }

    fn record(&mut self, key: ScanKey, world: &World) {
        self.key = Some(key);
        self.versions.clear();
        self.versions.extend(Self::versions(world));
    }

    pub(super) fn invalidate(&mut self) {
        self.key = None;
    }
}

impl Renderer {
    fn prefetch_key(&self, eye: [f32; 3]) -> ScanKey {
        ScanKey {
            eye,
            lod_bias: self.lod_bias,
            cache_len: self.meshes.len(),
            inflight: self.model_prefetch.inflight_len(),
        }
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
            // 等大的新旧模型互换时，条数和字节数都不变。
            self.prefetch_scan.invalidate();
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
    pub(super) fn trim_models(&mut self, world: &World, eye: [f32; 3]) {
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
    pub(super) fn await_visible_prefetch(&mut self, list: &DrawList) {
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

    /// 把在飞名额补满：按"离相机最近且尚未驻留"依次交给后台 worker 池。
    ///
    /// 每帧只在 `end_model_frame` 调一次。上次扫描已确认半径内没有候选、且输入
    /// 指纹未变时直接返回：50k 静态单模型场景首帧扫一次后稳态零扫描；流式场景
    /// 相机每帧移动，指纹变化照常扫描（S5 仅 128 个实体）。
    fn fill_prefetch(&mut self, context: &GpuContext, world: &World, eye: [f32; 3]) {
        if self.model_prefetch.expire_failures() {
            self.prefetch_scan.invalidate();
        }
        // 无 LOD，所有候选都指向同一已驻留模型，移动相机也不会产生预取项。
        if self
            .static_draw_cache
            .as_ref()
            .is_some_and(|cache| cache.list.len() == world.count::<MeshRenderer>())
            || self.prefetch_scan.matches(self.prefetch_key(eye), world)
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
                self.prefetch_scan.record(self.prefetch_key(eye), world);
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
        self.prefetch_scan.invalidate();
    }

    /// 帧开始：清本帧驻留标记、接收已完成的预取、按预算收敛。
    ///
    /// 预取发起只在帧末做一次（`end_model_frame`）：首帧渲染完才发第一批任务，
    /// 避免 worker 和首帧管线创建争 wgpu 设备锁 / CPU。
    pub(super) fn begin_model_frame(&mut self, world: &World, eye: [f32; 3]) {
        self.prefetch_wait = std::time::Duration::ZERO;
        self.meshes.begin_frame();
        self.drain_prefetch();
        self.trim_models(world, eye);
    }

    /// 帧结束：解除固定、收预取结果、按距离 + 预算淘汰、补满预取名额。
    pub(super) fn end_model_frame(&mut self, context: &GpuContext, world: &World, eye: [f32; 3]) {
        self.meshes.end_frame();
        self.drain_prefetch();
        self.trim_models(world, eye);
        self.fill_prefetch(context, world, eye);
    }
}
