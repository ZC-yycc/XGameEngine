//! 按固定顺序派发 Lua 挂载与模块批回调，帧末统一结算命令。

mod observation;
mod reports;
pub use observation::ScriptObservation;
mod sources;
use reports::Reports;
pub use reports::{HookCost, ScriptHook, ScriptNotice, ScriptPhase};

use std::cell::{Ref, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use xgc_asset::{AssetCatalog, AssetPaths, SearchPaths};
use xgc_base::scene_catalog::SceneCatalog;
use xgc_base::{EntityId, EntityKey};
use xgc_world::{
    AudioCommand, AudioMixer, Command, ListenerPose, SaveGame, SaveVars, Script, World,
};

use crate::engine_api::Commands;
use crate::input_api::{InputView, RawInput};
use crate::prefab_source::PrefabSource;
use crate::save_source::SaveSource;
use crate::scene_api::SceneContext;
use crate::view::ScriptView;
use crate::LuaHost;
use sources::{BatchSources, MountVm};

struct Mount {
    slot: usize,
    path: String,
    vm: Option<MountVm>,
    mount_failed: bool,
}

impl Mount {
    fn dispatch(
        &self,
        entity: EntityId,
        kind: ScriptHook,
        hook: impl FnOnce(&LuaHost) -> Result<bool, String>,
        reports: &mut Reports,
    ) {
        if let Some(MountVm::Entity(vm)) = &self.vm {
            let start = reports.start_hook();
            let result = hook(&vm.host);
            if let Some(start) = start.filter(|_| result != Ok(false)) {
                reports.record_hook(
                    start,
                    Some((entity, self.slot)),
                    &self.path,
                    &vm.source,
                    kind,
                );
            }
            vm.report_hook(reports, Some((entity, self.slot)), &self.path, kind, result);
        }
    }
}

#[derive(Default)]
struct EntityScripts {
    mounts: Vec<Mount>,
    // 同一实体的挂载共享待结算写入，后执行的 UI 调用才能读到先前挂载修改的字段。
    commands: Commands,
}

impl EntityScripts {
    fn is_stable_batch(&self, script: &Script) -> bool {
        self.mounts.len() == script.paths.len()
            && self.mounts.iter().zip(&script.paths).all(|(mount, path)| {
                mount.path == *path && matches!(mount.vm, Some(MountVm::Batch(_)))
            })
    }

    fn reconcile(
        &mut self,
        entity: EntityId,
        script: &Script,
        error: &mut Reports,
    ) -> Vec<Rc<std::path::Path>> {
        if self
            .mounts
            .iter()
            .map(|mount| (mount.slot, mount.path.as_str()))
            .eq(mounted_paths(script))
        {
            return Vec::new();
        }

        // 相同路径按出现顺序认回旧 VM。先取到的副本始终优先保留。
        let mut previous = std::mem::take(&mut self.mounts);
        self.mounts
            .extend(mounted_paths(script).map(|(slot, path)| {
                if let Some(index) = previous.iter().position(|mount| mount.path == path) {
                    let mut mount = previous.remove(index);
                    mount.slot = slot;
                    mount
                } else {
                    Mount {
                        slot,
                        path: path.to_owned(),
                        vm: None,
                        mount_failed: false,
                    }
                }
            }));
        let mut removed_batches = Vec::new();
        for mount in previous {
            if let Some(MountVm::Batch(path)) = &mount.vm {
                // 同一模块可由重复路径或 GUID 和路径同时挂载，成员只登记一次。
                if !self.batch_paths().any(|kept| kept == *path) {
                    removed_batches.push(Rc::clone(path));
                }
            }
            mount.dispatch(entity, ScriptHook::Destroy, LuaHost::destroy, error);
        }
        removed_batches
    }

    fn prepare_mounts(
        &mut self,
        assets: &AssetPaths,
        view: &Rc<RefCell<ScriptView>>,
        batches: &mut BatchSources,
        entity: EntityId,
        error: &mut Reports,
    ) {
        for mount in &mut self.mounts {
            if mount.vm.is_none() {
                let mut attempt = error.attempt();
                match batches.load(
                    assets,
                    view,
                    entity,
                    &mount.path,
                    &self.commands,
                    &mut attempt,
                ) {
                    Ok(vm) => {
                        if let MountVm::Batch(path) = &vm {
                            batches.add_member(path, entity);
                        }
                        if std::mem::take(&mut mount.mount_failed) {
                            error.record(
                                ScriptPhase::Mounted,
                                Some((entity, mount.slot)),
                                &mount.path,
                                batches.trace(&vm),
                                "",
                            );
                        }
                        mount.vm = Some(vm);
                    }
                    Err(err) => {
                        mount.mount_failed = error.pending.is_some();
                        let err = error.mount_error(
                            ScriptPhase::Mount,
                            &mount.path,
                            (entity, mount.slot),
                            reports::Trace {
                                attempted: attempt.revision.as_deref(),
                                ..Default::default()
                            },
                            err,
                        );
                        note_error(error, err);
                    }
                }
            }
        }
    }

    fn dispatch(
        &self,
        entity: EntityId,
        kind: ScriptHook,
        hook: impl Fn(&LuaHost) -> Result<bool, String>,
        error: &mut Reports,
    ) {
        for mount in &self.mounts {
            mount.dispatch(entity, kind, &hook, error);
        }
    }

    fn has_entity_mounts(&self) -> bool {
        self.mounts
            .iter()
            .any(|mount| matches!(mount.vm, Some(MountVm::Entity(_))))
    }

    fn batch_paths(&self) -> impl Iterator<Item = Rc<std::path::Path>> + '_ {
        self.mounts.iter().filter_map(|mount| match &mount.vm {
            Some(MountVm::Batch(path)) => Some(Rc::clone(path)),
            _ => None,
        })
    }

    fn drain_into(&self, pending: &mut Vec<Command>) {
        pending.append(&mut self.commands.borrow_mut());
    }
}

pub struct ScriptRuntime {
    assets: AssetPaths,
    entries: BTreeMap<EntityId, EntityScripts>,
    batches: BatchSources,
    view: Rc<RefCell<ScriptView>>,
    entity_keys: Vec<(EntityId, EntityKey)>,
    script_keys: Vec<(EntityId, EntityKey)>,
    /// 纯批挂载在脚本代际未变时无需重扫 10k 个实体。
    batch_script_epoch: Option<u64>,
    time: f32,
    /// 脚本时间倍率；默认 1.0，由 `set_time_scale` 在帧末提交、下一帧生效。
    ///
    /// 时间倍率从下一帧起影响时间推进，不得改写本帧已刷入 `ScriptView` 的 `delta` 和 `time`。
    time_scale: f32,
    /// 本帧第一处脚本错误。宿主（`run-scripts` / `trace`）据此标记帧失败。
    reports: Reports,
    observation: Option<Box<ScriptObservation>>,
}

impl ScriptRuntime {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self::with_assets(AssetPaths::new(root, SearchPaths::default(), None))
    }

    pub fn with_catalog(root: impl Into<PathBuf>, catalog: AssetCatalog) -> Self {
        Self::with_assets(AssetPaths::new(root, SearchPaths::default(), Some(catalog)))
    }

    pub fn with_assets(assets: AssetPaths) -> Self {
        Self::build(assets, None)
    }

    /// 注入宿主提供的预制体来源与组件目录；独立运行时没有装载器，
    /// `spawn_prefab` 会返回 `nil`。
    pub fn with_prefab_source(assets: AssetPaths, source: PrefabSource) -> Self {
        Self::build(assets, Some(Rc::new(source)))
    }

    /// 注入宿主提供的存档来源。缺少来源时禁止存档文件查询与变量读写。
    pub fn set_save_source(&mut self, source: SaveSource) {
        self.view.borrow_mut().save_source = Some(Rc::new(source));
    }

    fn build(assets: AssetPaths, prefab_source: Option<Rc<PrefabSource>>) -> Self {
        let mut view = ScriptView::default();
        view.prefab_source = prefab_source;
        Self {
            assets,
            entries: BTreeMap::new(),
            batches: BatchSources::default(),
            view: Rc::new(RefCell::new(view)),
            entity_keys: Vec::new(),
            script_keys: Vec::new(),
            batch_script_epoch: None,
            time: 0.0,
            time_scale: 1.0,
            reports: Reports::default(),
            observation: None,
        }
    }

    pub fn profile_hooks(&mut self, active: bool) {
        self.reports.profiling = active;
        if !active {
            self.reports.slowest = None;
        }
    }
    pub fn take_slowest_hook(&mut self) -> Option<HookCost> {
        self.reports.slowest.take()
    }

    pub fn take_cutscene_request(&mut self) -> Option<crate::CutsceneRequest> {
        self.view.borrow_mut().cutscene_request.take()
    }
    pub fn set_cutscene_status(&mut self, status: Option<crate::CutsceneStatus>) {
        self.view.borrow_mut().cutscene = status.map(Box::new);
    }

    /// 宿主按步首值选择本步执行的系统。脚本提交的新值从下一步生效。
    pub fn game_paused(&self) -> bool {
        self.view.borrow().game_paused
    }

    /// 执行一帧脚本；脚本写入的命令在帧末统一 plan / apply。
    ///
    /// 单帧内第一处错误记在 `reports` 里，由 [`Self::take_error`] 取走：命令行的
    /// trace / run-scripts 需要据此退出 2，不能只靠 stderr。
    pub fn run_frame(&mut self, world: &mut World, dt: f32) {
        self.reports.first = None;
        if let Some(step) = &mut self.observation {
            step.begin(&self.view.borrow(), world);
        }
        if self.game_paused() {
            // 不执行批更新或重放动画事件。暂停回调仍通过同一套命令计划提交。
            self.view.borrow_mut().in_paused_update = true;
            self.refresh_view(world, 0., true);
            let mut pending = Vec::new();
            for (&entity, scripts) in &self.entries {
                if scripts.has_entity_mounts()
                    && world.key(entity).is_some()
                    && !self.view.borrow().is_destroyed(entity.raw())
                {
                    scripts.dispatch(
                        entity,
                        ScriptHook::PausedUpdate,
                        LuaHost::paused_update,
                        &mut self.reports,
                    );
                    scripts.drain_into(&mut pending);
                }
            }
            self.view.borrow_mut().in_paused_update = false;
            self.commit_frame(world, pending);
            return;
        }
        if let Err(reason) = world.dispatch_actions() {
            note_error(&mut self.reports, reason);
        }
        // 没有任何 Script 组件时，帧宿主仍需推进脚本时钟和清理输入边沿，
        // 但不需要为每个实体重建 ScriptView、扫描挂载或整理批次。这个快路径
        // 保留 time_scale 语义，等项目之后挂载脚本时下一帧仍走完整初始化流程。
        if self.entries.is_empty() && world.count::<Script>() == 0 {
            if let Some(scale) = self.view.borrow_mut().take_time_scale() {
                self.time_scale = scale;
            }
            self.time += dt * self.time_scale;
            self.discard_action_edges();
            return;
        }
        // 本帧统一使用帧首倍率。`set_time_scale` 写入后立即可读，下一帧才影响时间推进。
        // 倍率为 0 时仍派发 `update`，跳过 `fixed_update`。
        let paused = self.time_scale == 0.0;
        let dt = dt * self.time_scale;
        self.time += dt;
        let fast_batch = self.batch_script_epoch == Some(world.script_epoch());
        if fast_batch {
            self.refresh_view(world, dt, false);
        } else {
            let refresh_entities = !self.batch_view_is_stable(world);
            self.refresh_view(world, dt, refresh_entities);
            self.script_keys.clear();
            world.for_each::<Script>(|key, script| {
                if mounted_paths(script).next().is_some() {
                    if let Some(entity) = world.entity(key) {
                        self.script_keys.push((entity, key));
                    }
                }
            });
            self.script_keys.sort_unstable_by_key(|&(id, _)| id);
        }

        let mut pending = Vec::new();
        let error = &mut self.reports;
        if !fast_batch {
            let mut removed_batch_members = Vec::new();
            self.entries.retain(|&entity, scripts| {
                if self
                    .script_keys
                    .binary_search_by_key(&entity, |&(id, _)| id)
                    .is_ok()
                {
                    return true;
                }
                // 挂载已退出，现在只收销毁钩子的写入。
                scripts.commands.borrow_mut().clear();
                removed_batch_members.extend(
                    scripts
                        .batch_paths()
                        .map(|path| (path, entity))
                        .collect::<Vec<_>>(),
                );
                if scripts.has_entity_mounts() {
                    scripts.dispatch(entity, ScriptHook::Destroy, LuaHost::destroy, error);
                }
                if world.key(entity).is_none() {
                    // 对已删除实体自身的写入应被忽略，不能因此连带拒绝对其他实体的写入。
                    scripts
                        .commands
                        .borrow_mut()
                        .retain(|command| match command {
                            Command::SetField { entity: target, .. }
                            | Command::AddComponent { entity: target, .. }
                            | Command::RemoveComponent { entity: target, .. }
                            | Command::Despawn { entity: target } => *target != entity,
                            Command::Replace { data } => data.id != entity,
                            Command::Spawn { .. } => true,
                        });
                }
                scripts.drain_into(&mut pending);
                false
            });
            for (path, entity) in removed_batch_members {
                self.batches.remove_member(&path, entity);
            }
            for &(entity, key) in &self.script_keys {
                let script = world.get::<Script>(key).expect("脚本组件在派发期间只读");
                let scripts = self.entries.entry(entity).or_default();
                for path in scripts.reconcile(entity, script, error) {
                    self.batches.remove_member(&path, entity);
                }
                scripts.prepare_mounts(&self.assets, &self.view, &mut self.batches, entity, error);
                // 同一步更早的钩子可能已经销毁了本实体。此时跳过 start、update 和 fixed_update，
                // 仍要保留挂载，让下一帧的 entries.retain 能按顺序派发 on_destroy。
                let destroyed = self.view.borrow().is_destroyed(entity.raw());
                if !destroyed {
                    // 保留 XGC 按实体派发的阶段；同一实体在每个阶段按挂载顺序调用。
                    if scripts.has_entity_mounts() {
                        scripts.dispatch(entity, ScriptHook::Start, LuaHost::start, error);
                        scripts.dispatch(entity, ScriptHook::Update, LuaHost::update, error);
                        if !paused {
                            scripts.dispatch(
                                entity,
                                ScriptHook::FixedUpdate,
                                LuaHost::fixed_update,
                                error,
                            );
                        }
                    }
                }
                scripts.drain_into(&mut pending);
            }
            // 先派发本步物理碰撞，再派发上一步 Animator 排入的动画事件；事件写入同批结算。
            // 同一步被销毁的实体与普通钩子同规则：不再收到残余事件。
            for event in world.collision_events() {
                if self.view.borrow().is_destroyed(event.entity.raw()) {
                    continue;
                }
                if let Some(scripts) = self.entries.get(&event.entity) {
                    if scripts.has_entity_mounts() {
                        scripts.dispatch(
                            event.entity,
                            if event.enter {
                                ScriptHook::CollisionEnter
                            } else {
                                ScriptHook::CollisionExit
                            },
                            |host| host.collision(event.enter, event.other),
                            error,
                        );
                    }
                    scripts.drain_into(&mut pending);
                }
            }
            for event in world.animation_events() {
                if self.view.borrow().is_destroyed(event.entity.raw()) {
                    continue;
                }
                if let Some(scripts) = self.entries.get(&event.entity) {
                    if scripts.has_entity_mounts() {
                        let handled = std::cell::Cell::new(false);
                        scripts.dispatch(
                            event.entity,
                            ScriptHook::Animation,
                            |host| {
                                let called = host.anim_event(&event.name)?;
                                if called {
                                    handled.set(true);
                                }
                                Ok(called)
                            },
                            error,
                        );
                        // 一个事件可能分发给多个挂载。只有至少一个回调成功，才把它记为已处理。
                        if handled.get() {
                            if let Some(step) = &mut self.observation {
                                step.handled.push(event.clone());
                            }
                        }
                    }
                    scripts.drain_into(&mut pending);
                }
            }
            // 只有挂载变化时才需认定是否全为批模块。稳定帧不重复遍历所有挂载。
            let batch_only = !self.entries.is_empty()
                && self.entries.values().all(|scripts| {
                    scripts
                        .mounts
                        .iter()
                        .all(|mount| matches!(mount.vm, Some(MountVm::Batch(_))))
                });
            self.batch_script_epoch = batch_only.then_some(world.script_epoch());
        }
        // 批回调读本步物理完成后的世界，成功写入排在同一步的挂载钩子之后。
        self.batches.run(world, &mut pending, error);
        let fast_applied = if pending.is_empty() {
            match self.batches.try_apply_fast_vec3(world) {
                Ok(applied) => applied,
                Err(message) => {
                    note_error(&mut self.reports, format!("命令应用失败：{message}"));
                    return;
                }
            }
        } else {
            false
        };
        if !fast_applied {
            self.batches.materialize_fast_vec3(&mut pending);
        }
        self.commit_frame(world, pending);
    }

    fn commit_frame(&mut self, world: &mut World, pending: Vec<Command>) {
        self.discard_action_edges();
        let mut view = self.view.borrow_mut();
        let gravity = view.take_physics_gravity();
        let time_scale = view.take_time_scale();
        // 两个队列不能同时保持可变借用；物理输入通常为空，空 Vec 不分配。
        let physics_inputs = std::mem::take(&mut view.physics_inputs);
        let character_moves = std::mem::take(&mut view.character_moves);
        let body_velocities = view.body_velocities.drain(..);
        // 倍率不是命令：命令计划失败也要提交，否则暂停请求会随坏命令一起丢失。
        if let Some(scale) = time_scale {
            self.time_scale = scale;
        }
        if !pending.is_empty() {
            match world.try_apply_batch_set_fields(&pending) {
                Ok(true) => {}
                Ok(false) => {
                    let plan = world.plan(pending);
                    if !plan.is_valid() {
                        note_error(
                            &mut self.reports,
                            format!("命令计划无效：{:?}", plan.diagnostics),
                        );
                        return;
                    }
                    if let Err(diagnostics) = world.apply(&plan) {
                        note_error(&mut self.reports, format!("命令应用失败：{diagnostics:?}"));
                        return;
                    }
                }
                Err(message) => {
                    note_error(&mut self.reports, format!("命令应用失败：{message}"));
                    return;
                }
            }
        }
        if let Some(gravity) = gravity {
            world.set_physics_gravity(gravity);
        }
        for (entity, linear) in body_velocities {
            world.queue_body_velocity(entity, linear);
        }
        for (entity, input) in physics_inputs {
            world.queue_physics_input(entity, input);
        }
        for (entity, displacement) in character_moves {
            world.queue_character_move(entity, displacement);
        }
    }

    /// 绑定项目的关卡顺序与已加载场景传给脚本的原始路径。
    pub fn set_scene_context(&mut self, catalog: Rc<SceneCatalog>, current_scene: String) {
        self.view.borrow_mut().scene = Some(SceneContext::new(catalog, current_scene));
    }

    /// 借用 Lua 读到的当前场景名。单世界宿主没有场景目录时返回 `None`。
    pub fn current_scene(&self) -> Option<Ref<'_, str>> {
        Ref::filter_map(self.view.borrow(), |view| {
            view.scene.as_ref().map(SceneContext::current)
        })
        .ok()
    }

    /// 会话设置独立于场景和关卡进度。
    pub fn set_language(&mut self, language: xgc_base::Language) {
        self.view.borrow_mut().language = language;
    }

    /// 以 `time_scale` 推进的脚本累计时间，存档用 `game_time` 记录同一数值。
    pub fn time(&self) -> f32 {
        self.time
    }

    /// 取走最后一次请求。路径解析和失败诊断都由帧末宿主负责。
    pub fn take_scene_request(&mut self) -> Option<String> {
        self.view.borrow_mut().scene_request.take()
    }

    /// 取走本帧脚本登记的粒子爆发请求，由宿主在粒子推进前提交。
    pub fn take_particle_bursts(&mut self) -> Vec<(EntityId, u32)> {
        std::mem::take(&mut self.view.borrow_mut().particle_bursts)
    }

    /// 同帧多次存档仅保留最后一次请求，供宿主取走。
    pub fn take_save_request(&mut self) -> Option<String> {
        self.view.borrow_mut().take_save_request()
    }

    /// 取走本帧最后一次读档请求。
    pub fn take_load_request(&mut self) -> Option<String> {
        self.view.borrow_mut().take_load_request()
    }

    /// 丢弃本帧尚未消费的存档 / 读档请求（脚本或宿主帧失败时调）。
    pub fn discard_save_requests(&mut self) {
        self.view.borrow_mut().clear_save_requests();
    }

    /// 把当前变量表摊进一份存档（全局 + 各实体 vars）。
    pub fn write_save_vars(&self, save: &mut SaveGame) {
        self.view.borrow().save_vars().write_into(save);
    }

    /// 用存档替换当前变量表（读档语义：替换不是合并）。
    pub fn apply_save_vars(&self, save: &SaveGame) {
        self.view.borrow_mut().save_vars_mut().read_from(save);
    }

    /// 当前变量表的只读借用，供宿主清掉已不存在实体或构造快照。
    pub fn save_vars(&self) -> Ref<'_, SaveVars> {
        Ref::map(self.view.borrow(), |view| view.save_vars())
    }

    /// 读档套用变量后清掉已不在世界里的实体变量。
    pub fn retain_save_entities(&mut self, live: &std::collections::BTreeSet<EntityId>) {
        self.view
            .borrow_mut()
            .save_vars_mut()
            .per_entity
            .retain(|entity, _| live.contains(entity));
    }

    /// 按旧世界的快照派发卸载钩子，发布新场景名并返回卸载时已经分配到的 ID 水位。
    pub fn complete_scene_switch(&mut self, previous: &World, path: String) -> u64 {
        self.refresh_view(previous, 0.0, true);
        // 卸载错误仍进 stderr，局部错误槽让它们不会把已装载的目标判成脚本帧失败。
        let mut unload_error = Reports {
            pending: self.reports.pending.take(),
            ..Reports::default()
        };
        for (&entity, scripts) in &self.entries {
            scripts.dispatch(
                entity,
                ScriptHook::Destroy,
                LuaHost::destroy,
                &mut unload_error,
            );
        }
        self.reports.pending = unload_error.pending;
        self.entries.clear();
        self.batches = BatchSources::default();
        self.entity_keys.clear();
        self.script_keys.clear();
        self.batch_script_epoch = None;

        let mut view = self.view.borrow_mut();
        view.game_paused = false;
        view.cutscene = None;
        view.cutscene_request = None;
        view.entities.clear();
        view.pending_spawns.clear();
        view.body_velocities.clear();
        view.physics_inputs.clear();
        view.character_moves.clear();
        // 旧世界的物理查询句柄属于被拆掉的场景，不能留给新场景脚本误用。
        view.raycast = xgc_world::RaycastHandle::default();
        view.reset_physics_gravity(xgc_world::DEFAULT_GRAVITY);
        view.particle_bursts.clear();
        // 听者和播放命令属于旧世界，脚本覆盖的主音量和总线音量属于播放会话。
        view.audio.listener = None;
        view.audio.commands.clear();
        view.scene_request = None;
        view.save_request = None;
        view.load_request = None;
        // 每实体变量绑定旧场景的实体 ID，切场景必须清；全局变量跨场景保留。
        view.save_vars.clear_entities();
        view.scene = view.scene.as_ref().map(|scene| scene.with_current(path));
        view.spawn_cursor
    }

    /// 仅打开的调试会话收集明细，避免 Player 为每条错误额外构造副本。
    pub fn enable_script_notices(&mut self) {
        self.reports.pending.get_or_insert_with(Default::default);
        self.observation.get_or_insert_with(Default::default);
    }

    pub fn drain_script_notices(&mut self) -> impl Iterator<Item = ScriptNotice> + '_ {
        self.reports
            .pending
            .iter_mut()
            .flat_map(|items| items.drain(..))
    }

    /// 宿主可以在当前调度阶段检查 Lua 是否成功，再消费步末诊断。
    pub fn has_frame_error(&self) -> bool {
        self.reports.first.is_some()
    }

    /// 取走本帧第一处脚本错误（没有则 `None`）。
    pub fn take_error(&mut self) -> Option<String> {
        self.reports.first.take()
    }

    /// 帧末结算播放命令，保留队列容量。脚本设置的音量覆盖作者缺省值。
    pub fn finish_audio_frame(
        &mut self,
        authored_mix: AudioMixer,
        consume: impl FnOnce(AudioMixer, Option<ListenerPose>, std::vec::Drain<'_, AudioCommand>),
    ) {
        let mut view = self.view.borrow_mut();
        let audio = &mut view.audio;
        consume(
            audio.mix(authored_mix),
            audio.listener,
            audio.commands.drain(..),
        );
    }

    fn refresh_view(&mut self, world: &World, dt: f32, refresh_entities: bool) {
        if refresh_entities {
            self.entity_keys.clear();
            self.entity_keys.reserve(world.len());
            self.entity_keys.extend(world.entity_keys());
        }
        let mut view = self.view.borrow_mut();
        view.delta = dt;
        view.time = self.time;
        view.reset_time_scale(self.time_scale);
        if refresh_entities {
            view.refresh_entities(world, &mut self.entity_keys);
        }
        view.refresh_cameras(world);
        view.spawn_cursor = world.next_entity_id().raw();
        view.pending_spawns.clear();
        view.audio.authored_mix = world.audio_mixer();
        // 独立脚本调用方未消费时，旧请求也不能漏进下一帧。
        view.scene_request = None;
        view.save_request = None;
        view.load_request = None;
        view.particle_bursts.clear();
        view.physics_inputs.clear();
        view.character_moves.clear();
        view.raycast = world.raycast_handle();
        view.reset_physics_gravity(world.physics_gravity());
        view.audio.commands.clear();
    }

    /// 批模块直接从 `World` 读取列，稳定运行时不需要为每个实体复制完整的脚本视图。
    /// 只有脚本实体集合或挂载路径发生变化时才恢复完整刷新，确保新增实体、脚本替换和
    /// 逐实体模块仍在下一帧看到完整快照。
    fn batch_view_is_stable(&self, world: &World) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        let mut count = 0;
        let mut stable = true;
        world.for_each::<Script>(|key, script| {
            if let Some(entity) = world.entity(key) {
                if mounted_paths(script).next().is_some() {
                    count += 1;
                    if !self
                        .entries
                        .get(&entity)
                        .is_some_and(|scripts| scripts.is_stable_batch(script))
                    {
                        stable = false;
                    }
                }
            }
        });
        stable && count == self.entries.len()
    }

    /// 重新读取所有挂载。候选模块均通过初始化后再替换活动代码，运行期状态留在原 VM。
    pub fn reload_all(&mut self) -> Result<(), String> {
        self.reload_modules(false).map(|_| ())
    }

    /// 仅由编辑器定时调用。失败后记住已看到的版本，下次保存时连同积压的修改一起重试。
    pub fn poll_reload(&mut self) -> Result<usize, String> {
        if self.assets.package_catalog().is_some() {
            return Ok(0);
        }
        let mut changed = self.batches.observe();
        for mount in self
            .entries
            .values_mut()
            .flat_map(|scripts| &mut scripts.mounts)
        {
            if let Some(MountVm::Entity(vm)) = &mut mount.vm {
                changed |= vm.observe();
            }
        }
        if changed {
            self.reload_modules(true)
        } else {
            Ok(0)
        }
    }

    fn reload_modules(&mut self, changed_only: bool) -> Result<usize, String> {
        if self.assets.package_catalog().is_some() {
            return Err("已验证的游戏包不支持脚本热重载".into());
        }
        let mut modules = Vec::new();
        for (&entity, scripts) in &mut self.entries {
            for Mount { slot, path, vm, .. } in &mut scripts.mounts {
                let Some(MountVm::Entity(vm)) = vm else {
                    continue;
                };
                let mut attempt = self.reports.attempt();
                let owner = (entity, *slot);
                if let Some(candidate) = vm
                    .prepare_reload(
                        path,
                        changed_only,
                        &self.view,
                        &scripts.commands,
                        None,
                        &mut attempt,
                    )
                    .map_err(|err| {
                        self.reports.mount_error(
                            ScriptPhase::ReloadFailed,
                            path,
                            owner,
                            vm.trace(attempt.revision.as_deref()),
                            err,
                        )
                    })?
                {
                    modules.push((vm, candidate, owner, path));
                }
            }
        }
        let batches = self
            .batches
            .prepare_reloads(changed_only, &self.view, &mut self.reports)?;
        let mut count = modules.len();
        for (vm, candidate, owner, path) in modules {
            vm.commit_reload(candidate);
            self.reports
                .record(ScriptPhase::Reloaded, Some(owner), path, vm.trace(None), "");
        }
        for (batch, candidate) in batches {
            count += batch.commit_reload(candidate, &mut self.reports);
        }
        Ok(count)
    }

    pub fn entity_count(&self) -> usize {
        self.entries
            .values()
            .filter(|scripts| scripts.mounts.iter().any(|mount| mount.vm.is_some()))
            .count()
    }

    /// 已成功加载的挂载数，同一实体的多个 VM 分开计数。
    pub fn script_count(&self) -> usize {
        self.entries
            .values()
            .flat_map(|scripts| &scripts.mounts)
            .filter(|mount| mount.vm.is_some())
            .count()
    }

    /// 无设备边沿的调用方只需提交当前按住状态，转换会在下一帧消费。
    pub fn set_action(&mut self, action: &str, down: bool) {
        let mut view = self.view.borrow_mut();
        let state = view.action_mut(action);
        state.pressed |= down && !state.down;
        state.released |= !down && state.down;
        state.down = down;
    }

    /// 宿主已折叠逐个绑定的边沿，不能再从动作的按住状态推导一次。
    pub fn set_action_input(&mut self, action: &str, down: bool, pressed: bool, released: bool) {
        let mut view = self.view.borrow_mut();
        let state = view.action_mut(action);
        state.down = down;
        state.pressed |= pressed;
        state.released |= released;
    }

    pub fn discard_action_edges(&mut self) {
        for state in self.view.borrow_mut().actions.values_mut() {
            state.pressed = false;
            state.released = false;
        }
    }

    pub fn clear_actions(&mut self) {
        self.view.borrow_mut().actions.clear();
    }

    /// 宿主每步写入原始键鼠采样；`script_keys` 等历史状态不受影响。
    pub fn set_raw_input(&mut self, input: RawInput) {
        self.view.borrow_mut().input = InputView::from_raw(&input);
    }

    pub fn clear_raw_input(&mut self) {
        self.view.borrow_mut().input = InputView::default();
    }

    /// 外部输入桥：设置模拟量轴，脚本 `axis` 下一帧可见。
    pub fn set_axis(&mut self, axis: &str, value: f32) {
        let mut view = self.view.borrow_mut();
        if let Some(current) = view.axes.get_mut(axis) {
            *current = value;
        } else {
            view.axes.insert(axis.to_owned(), value);
        }
    }

    pub fn clear_axes(&mut self) {
        self.view.borrow_mut().axes.clear();
    }
}

fn mounted_paths(script: &Script) -> impl Iterator<Item = (usize, &str)> {
    script
        .paths
        .iter()
        .map(String::as_str)
        .enumerate()
        .filter(|(_, path)| !path.is_empty())
}

fn note_error(reports: &mut Reports, err: String) {
    eprintln!("script: {err}");
    reports.first.get_or_insert(err);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_world_fast_path_preserves_clock_and_clears_edges() {
        let mut runtime = ScriptRuntime::new("empty-runtime-fast-path");
        let mut world = World::new();
        runtime.set_action("Jump", true);
        runtime.view.borrow_mut().stage_time_scale(0.5);

        runtime.run_frame(&mut world, 0.2);

        assert!((runtime.time() - 0.1).abs() < 1e-6);
        let action = runtime.view.borrow().actions.get("Jump").copied().unwrap();
        assert!(action.down);
        assert!(!action.pressed);
        assert!(!action.released);

        runtime.run_frame(&mut world, 0.2);
        assert!((runtime.time() - 0.2).abs() < 1e-6);
    }
}
