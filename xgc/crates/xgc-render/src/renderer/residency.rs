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

/// 行只借用当前帧的缓存，不为监视器保留模型或图形资源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelState {
    Pending,
    Failed,
    Resident {
        bytes: usize,
        age: u64,
        rigid: bool,
        skin: bool,
    },
}

impl Renderer {
    /// 与场景一起失效的包括未完成的后台上传和同名资源。画质、设备及帧目标保持原状。
    pub fn replace_scene_models(&mut self, meshes: Option<crate::MeshCache>) {
        self.model_prefetch = super::ModelPrefetch::new();
        self.prefetch_scan.invalidate();
        self.prefetch_wait = Default::default();
        self.static_draw_cache = None;
        self.animated_poses = Default::default();
        self.meshes = self.meshes.replacement(meshes);
        self.gpu_meshes = Default::default();
        self.skin_meshes = Default::default();
        self.ui_batch = None;
        self.reset_taa_history();
    }

    /// 包含尚未交付的结果，后台失败仍可能已由可见模型的同步路径恢复。
    pub fn model_states(&self) -> impl Iterator<Item = (&str, ModelState)> {
        self.model_prefetch
            .jobs()
            .map(|(name, failed)| {
                (
                    name,
                    if failed {
                        ModelState::Failed
                    } else {
                        ModelState::Pending
                    },
                )
            })
            .chain(self.meshes.residents().map(|(model, bytes, age)| {
                (
                    model,
                    ModelState::Resident {
                        bytes,
                        age,
                        rigid: self.gpu_meshes.get(model).is_some(),
                        skin: self.skin_meshes.get(model).is_some(),
                    },
                )
            }))
    }

    /// 手动结束冷却，不绕过预算、半径、距离选级和已驻留检查。
    pub fn retry_prefetch(&mut self) {
        self.model_prefetch.retry();
        self.prefetch_scan.invalidate();
    }

    fn prefetch_key(&self, eye: [f32; 3]) -> ScanKey {
        ScanKey {
            eye,
            lod_bias: self.lod_bias,
            cache_len: self.meshes.len(),
            inflight: self.model_prefetch.inflight_len(),
        }
    }

    /// 接收一条预取结果：CPU 侧插入缓存（已驻留则丢弃），GPU 侧替换 / 插入。
    fn accept_prefetch(&mut self, outcome: PrefetchOutcome, ahead: Option<&GpuContext>) {
        let PrefetchOutcome { model, result, .. } = outcome;
        let Ok(prefetched) = result else {
            // 失败不在这里报错：模型真正可见时同步 `get` 会按原路径给出错误。
            return;
        };
        let rigid = prefetched.mesh.skin.is_none() && prefetched.mesh.morph.is_none();
        if self.meshes.insert_prefetched(&model, prefetched.mesh) {
            // 只在提前到达时编译。主线程已在等可见模型时，直接走本次绘制的按需路径。
            if let Some(context) = ahead.filter(|_| rigid) {
                self.cache.instanced.prepare(
                    context,
                    super::hdr::HDR_FORMAT,
                    self.textures.as_ref().expect("已绑定预取设备"),
                    self.scene_sample_count(context),
                    prefetched.gpu.has_normals,
                );
            }
            // 同一个模型可能刚从 CPU 缓存淘汰、旧 GPU 资源还在；先清再挂新的。
            self.gpu_meshes.remove_model(&model);
            self.gpu_meshes.insert_prepared(model, prefetched.gpu);
        }
    }

    fn drain_prefetch(&mut self, context: &GpuContext) {
        while let Some(outcome) = self.model_prefetch.try_take() {
            self.accept_prefetch(outcome, Some(context));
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
                self.prefetch_wait
                    .record(start..std::time::Instant::now(), result.as_ref());
                if let Some(outcome) = result {
                    self.accept_prefetch(outcome, None);
                }
            }
        }
    }

    /// 只在有活动相机的流式场景提前排入两个候选，分别供解码和读盘。
    /// 此时没有设备，不等模型，也不向 CPU 或 GPU 驻留表塞占位条目。
    pub(super) fn start_streaming(&mut self, world: &World) {
        if world.count::<LodGroup>() == 0 {
            return;
        }
        if let Some((_, _, camera)) = world.active_camera() {
            self.fill_prefetch(world, camera.position, 2);
        }
    }

    fn bind_prefetch(&mut self, context: &GpuContext) {
        let textures = &self.textures;
        self.model_prefetch.bind_gpu(|| PrefetchGpu {
            device: context.device_handle(),
            queue: context.queue_handle(),
            textures: textures.as_ref().expect("帧目标已创建").clone(),
        });
    }

    /// 启动和帧末共用距离、在飞去重和预算。上次扫描已确认半径内没有候选时，
    /// 仅在输入变化后重扫，避免逐帧扫描静态世界。
    fn fill_prefetch(&mut self, world: &World, eye: [f32; 3], limit: usize) {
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
        while self.model_prefetch.inflight_len() < limit {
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
            if !self.model_prefetch.start(model, self.meshes.reader.clone()) {
                return;
            }
        }
        // 在飞名额已满（不是"没有候选"）：下次仍要扫描，清掉短路指纹。
        self.prefetch_scan.invalidate();
    }

    /// 帧开始：清本帧驻留标记、接收已完成的预取、按预算收敛。
    /// 首帧先交接设备，再等可见资产。反过来会与等设备的上传线程互锁。
    pub(super) fn begin_model_frame(&mut self, context: &GpuContext, world: &World, eye: [f32; 3]) {
        self.bind_prefetch(context);
        self.prefetch_wait = Default::default();
        self.meshes.begin_frame();
        self.drain_prefetch(context);
        self.trim_models(world, eye);
    }

    /// 帧结束：解除固定、收预取结果、按距离 + 预算淘汰、补满预取名额。
    pub(super) fn end_model_frame(&mut self, context: &GpuContext, world: &World, eye: [f32; 3]) {
        self.meshes.end_frame();
        self.drain_prefetch(context);
        self.trim_models(world, eye);
        self.fill_prefetch(world, eye, PREFETCH_DEPTH);
        self.bind_prefetch(context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MeshCache;
    use xgc_world::{Camera, GlobalTransform, LodLevel};

    #[test]
    fn shadow_bounds_follow_distance_but_keep_offscreen_primary_geometry() {
        let mut world = World::new();
        for x in [20.0, 120.0] {
            world.spawn((
                GlobalTransform {
                    position: [x, 0.0, 0.0],
                    ..Default::default()
                },
                LodGroup {
                    levels: vec![
                        LodLevel {
                            model: "builtin://cube".into(),
                            max_distance: 5.0,
                        },
                        LodLevel {
                            model: "builtin://triangle".into(),
                            max_distance: 10.0,
                        },
                    ],
                },
            ));
        }
        // 相机向 -Z 看，右侧实体也可能把影子投进视口。偏置恰好让它落在远级上界。
        let list =
            crate::draw::build_draw_list_for_camera(&world, [0.0; 3], 2.0, &Default::default());
        assert_eq!(list.len(), 1);
        assert_eq!(&*list.items[0].model, "builtin://triangle");
        let mut meshes = MeshCache::new(".");
        let fit = crate::shot::model_bounds(&world, &mut meshes, Some(&list))
            .unwrap()
            .unwrap();
        assert_eq!(fit.min, [19.5, -0.5, -0.5]);
        assert_eq!(fit.max, [20.5, 0.5, 0.5]);
        // 截图取景仍需覆盖整个场景；不能让上面的子集污染完整世界的包围盒。
        let full = crate::shot::scene_bounds(&world, &mut meshes)
            .unwrap()
            .unwrap();
        assert_eq!(full.max, [120.5, 0.5, 0.5]);
        let empty =
            crate::draw::build_draw_list_for_camera(&world, [0.0; 3], 1.0, &Default::default());
        assert!(crate::shot::model_bounds(&world, &mut meshes, Some(&empty))
            .unwrap()
            .is_none());
    }

    #[test]
    fn game_launch_queues_nearest_models_before_device_creation() {
        let mut world = World::new();
        world.spawn((GlobalTransform::default(), Camera::default()));
        for (name, z) in [("third", 30.0), ("first", 10.0), ("second", 20.0)] {
            world.spawn((
                GlobalTransform {
                    position: [0.0, 0.0, -z],
                    ..Default::default()
                },
                LodGroup {
                    levels: vec![LodLevel {
                        model: name.into(),
                        max_distance: 6.0,
                    }],
                },
            ));
        }
        let renderer = Renderer::for_game(MeshCache::new("."), &world, Default::default());
        assert!(renderer.meshes().is_empty());
        assert_eq!(renderer.gpu_mesh_count(), 0);
        assert!(renderer.model_prefetch.is_inflight("first"));
        assert!(renderer.model_prefetch.is_inflight("second"));
        assert!(!renderer.model_prefetch.is_inflight("third"));
    }

    #[test]
    fn loading_cache_cancels_before_device_and_preserves_budget() {
        let mut world = World::new();
        world.spawn((GlobalTransform::default(), Camera::default()));
        for n in 0..6 {
            world.spawn((
                GlobalTransform {
                    position: [0., 0., -(n as f32 + 10.)],
                    ..Default::default()
                },
                LodGroup {
                    levels: vec![LodLevel {
                        model: format!("part-{n}.glb"),
                        max_distance: 4.,
                    }],
                },
            ));
        }
        let mut cache = MeshCache::new(".");
        cache.set_budget_bytes(65536);
        let mut renderer = Renderer::for_game(cache, &world, Default::default());
        for _ in 0..12 {
            assert_eq!(
                renderer
                    .model_states()
                    .filter(|(_, s)| *s == ModelState::Pending)
                    .count(),
                2
            );
            let mut next = MeshCache::new(".");
            next.get("builtin://cube").unwrap().unwrap();
            renderer.replace_scene_models(Some(next));
            assert_eq!(renderer.meshes().budget_bytes(), 65536);
            assert_eq!(renderer.model_states().count(), 1);
            assert_eq!(renderer.model_states().next().unwrap().0, "builtin://cube");
            renderer.start_streaming(&world);
        }
        renderer.replace_scene_models(None);
        assert!(renderer.model_states().next().is_none());
    }

    #[test]
    fn game_launch_respects_quality_and_requires_an_active_camera() {
        let mut world = World::new();
        world.spawn((
            GlobalTransform {
                position: [0.0, 0.0, -12.0],
                ..Default::default()
            },
            LodGroup {
                levels: vec![
                    LodLevel {
                        model: "near".into(),
                        max_distance: 6.0,
                    },
                    LodLevel {
                        model: "far".into(),
                        max_distance: 15.0,
                    },
                ],
            },
        ));
        let settings = (
            crate::RenderSettings::default(),
            crate::RenderQuality {
                lod_scale: Some(0.5),
                ..Default::default()
            },
        );
        let launch = |world: &World| Renderer::for_game(MeshCache::new("."), world, settings);
        assert_eq!(launch(&world).model_prefetch.inflight_len(), 0);
        world.spawn((GlobalTransform::default(), Camera::default()));
        let renderer = launch(&world);
        assert!(renderer.model_prefetch.is_inflight("far"));
        assert!(!renderer.model_prefetch.is_inflight("near"));
    }
}
