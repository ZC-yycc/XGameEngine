//! 同一资产只建立一份批模块。已有全局钩子的挂载仍由各自 VM 管理生命周期。

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use mlua::Table;
use xgc_asset::AssetPaths;
use xgc_base::EntityId;
use xgc_world::{Command, World};

use crate::batch::BatchModule;
use crate::engine_api::Commands;
use crate::module::PreparedModule;
use crate::{sandbox, LuaHost, ScriptView};

use super::{
    note_error,
    reports::{Attempt, Revision, Trace},
    Reports, ScriptHook, ScriptPhase,
};

pub(super) enum MountVm {
    Entity(Box<MountedVm>),
    Batch(Rc<Path>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SourceStamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl From<Metadata> for SourceStamp {
    fn from(metadata: Metadata) -> Self {
        Self {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        }
    }
}

pub(super) struct MountedVm {
    pub(super) host: LuaHost,
    // 八个实体钩子和批回调各占一位，不能让批回调与启动钩子共用故障状态。
    failed_hooks: Cell<u16>,
    pub(super) source: PathBuf,
    revision: Option<Box<Revision>>,
    active: Option<SourceStamp>,
    observed: Option<SourceStamp>,
}

pub(super) struct Reload {
    module: PreparedModule,
    revision: Option<Box<Revision>>,
    stamp: Option<SourceStamp>,
}

impl MountedVm {
    // 每个 VM 独立记住报错的钩子。未调用、同帧其他钩子成功、仅重载成功均不能清除。
    pub(super) fn report_hook(
        &self,
        reports: &mut Reports,
        owner: Option<(EntityId, usize)>,
        path: &str,
        hook: ScriptHook,
        result: Result<bool, String>,
    ) {
        const { assert!((ScriptHook::Batch as u32) < u16::BITS) }
        let mask = 1_u16 << hook as u32;
        let failed = self.failed_hooks.get();
        match result {
            Err(err) => {
                if reports.pending.is_some() {
                    self.failed_hooks.set(failed | mask);
                    reports.record(ScriptPhase::Hook(hook), owner, path, self.trace(None), &err);
                }
                let message = match owner {
                    Some((entity, _)) => format!("脚本 {path} 实体 {entity}：{err}"),
                    None => err,
                };
                note_error(reports, message);
            }
            Ok(true) if failed & mask != 0 => {
                self.failed_hooks.set(failed & !mask);
                reports.record(
                    ScriptPhase::HookRecovered(hook),
                    owner,
                    path,
                    self.trace(None),
                    "",
                );
            }
            _ => {}
        }
    }

    pub(super) fn trace<'a>(&'a self, attempted: Option<&'a Revision>) -> Trace<'a> {
        Trace {
            source: Some(&self.source),
            active: self.revision.as_deref(),
            attempted,
        }
    }

    pub(super) fn observe(&mut self) -> bool {
        let current = fs::metadata(&self.source)
            .ok()
            .filter(Metadata::is_file)
            .map(SourceStamp::from);
        let changed = self.observed != current;
        self.observed = current;
        changed
    }

    pub(super) fn prepare_reload(
        &self,
        name: &str,
        changed_only: bool,
        view: &Rc<RefCell<ScriptView>>,
        commands: &Commands,
        batch_base: Option<&Table>,
        attempt: &mut Attempt,
    ) -> Result<Option<Reload>, String> {
        if changed_only && self.active == self.observed {
            return Ok(None);
        }
        let (source, stamp) = read_source(&self.source)?;
        attempt.capture(&source);
        // 初始化构造候选模块；步与步之间的世界和音频写入都要撤销。
        let module = initialize(
            view,
            commands,
            |_| false,
            || self.host.prepare_mount(name, &source, batch_base),
        )?;
        if batch_base.is_some() && module.batch_update.is_none() {
            return Err("切换到逐实体钩子后需要重新进入播放".into());
        }
        Ok(Some(Reload {
            module,
            stamp,
            revision: attempt.revision.take(),
        }))
    }

    pub(super) fn commit_reload(&mut self, reload: Reload) {
        self.host.commit_module(reload.module);
        self.revision = reload.revision;
        self.active = reload.stamp;
        self.observed = reload.stamp;
    }
}

pub(super) struct ActiveBatch {
    vm: MountedVm,
    module: BatchModule,
    base: Table,
    commands: Commands,
}

#[derive(Default)]
pub(super) struct BatchSources {
    active: BTreeMap<Rc<Path>, ActiveBatch>,
    aliases: BTreeMap<String, Rc<Path>>,
    entity_paths: BTreeSet<PathBuf>,
}

impl BatchSources {
    pub(super) fn load(
        &mut self,
        assets: &AssetPaths,
        view: &Rc<RefCell<ScriptView>>,
        entity: EntityId,
        name: &str,
        commands: &Commands,
        attempt: &mut Attempt,
    ) -> Result<MountVm, String> {
        if let Some(path) = self.aliases.get(name) {
            return Ok(MountVm::Batch(Rc::clone(path)));
        }
        let resolved = assets.resolve(name).map_err(|err| err.to_string())?;
        let known_entity = self.entity_paths.contains(&resolved);
        let packaged = assets.package_catalog().is_some();
        let canonical = if known_entity {
            None
        } else if packaged {
            // 已验清单只允许唯一的包内路径，不能把定位键当作磁盘路径。
            Some(resolved.clone())
        } else {
            Some(fs::canonicalize(&resolved).map_err(|err| format!("定位 {name} 失败：{err}"))?)
        };
        if let Some(path) = canonical.as_deref() {
            if let Some((path, _)) = self.active.get_key_value(path) {
                self.aliases.insert(name.to_owned(), Rc::clone(path));
                return Ok(MountVm::Batch(Rc::clone(path)));
            }
        }
        let (source, stamp) = if packaged {
            let bytes = assets.read_file(&resolved)?;
            (
                String::from_utf8(bytes).map_err(|e| format!("读取 {name} 失败：{e}"))?,
                None,
            )
        } else {
            read_source(&resolved)?
        };
        attempt.capture(&source);
        let mut host = LuaHost::new()?;
        let detect = !known_entity
            && canonical
                .as_ref()
                .is_none_or(|path| !self.entity_paths.contains(path));
        let base = detect
            .then(|| sandbox::globals_before_mount(&host.lua))
            .transpose()
            .map_err(|err| err.to_string())?;
        host.register_mounted(Rc::clone(commands), Rc::clone(view), entity.raw())?;
        let prepared = initialize(
            view,
            commands,
            |module: &PreparedModule| module.batch_update.is_none(),
            || host.prepare_mount(name, &source, base.as_ref()),
        )?;
        let update = prepared.batch_update.clone();
        host.commit_module(prepared);
        let vm = MountedVm {
            host,
            failed_hooks: Cell::default(),
            source: resolved,
            revision: attempt.revision.take(),
            active: stamp,
            observed: stamp,
        };
        if let Some(update) = update {
            let path = Rc::<Path>::from(canonical.expect("批脚本已解析实际路径"));
            let module = BatchModule::new(name.to_owned(), &vm.host, update)?;
            self.aliases.insert(name.to_owned(), Rc::clone(&path));
            self.active.insert(
                Rc::clone(&path),
                ActiveBatch {
                    vm,
                    module,
                    base: base.expect("批脚本已隔离挂载绑定"),
                    commands: Rc::clone(commands),
                },
            );
            return Ok(MountVm::Batch(path));
        }
        if let Some(path) = canonical {
            self.entity_paths.insert(path);
            self.entity_paths.insert(vm.source.clone());
        }
        Ok(MountVm::Entity(Box::new(vm)))
    }

    pub(super) fn add_member(&mut self, path: &Path, entity: EntityId) {
        let members = &mut self
            .active
            .get_mut(path)
            .expect("批挂载的资产已加载")
            .module
            .members;
        if let Err(index) = members.binary_search(&entity) {
            members.insert(index, entity);
        }
    }

    pub(super) fn trace<'a>(&'a self, mount: &'a MountVm) -> Trace<'a> {
        match mount {
            MountVm::Entity(vm) => vm.trace(None),
            MountVm::Batch(path) => self.active[path].vm.trace(None),
        }
    }

    pub(super) fn remove_member(&mut self, path: &Path, entity: EntityId) {
        let Some(batch) = self.active.get_mut(path) else {
            return;
        };
        if let Ok(index) = batch.module.members.binary_search(&entity) {
            batch.module.members.remove(index);
        }
    }

    pub(super) fn run(&mut self, world: &World, commands: &mut Vec<Command>, error: &mut Reports) {
        let before = self.active.len();
        self.active.retain(|_, batch| {
            if batch.module.members.is_empty() {
                return false;
            }
            let start = error.start_hook();
            let result = batch
                .module
                .run(&batch.vm.host, world, commands)
                .map(|()| true);
            if let Some(start) = start {
                error.record_hook(
                    start,
                    None,
                    &batch.module.name,
                    &batch.vm.source,
                    ScriptHook::Batch,
                );
            }
            batch
                .vm
                .report_hook(error, None, &batch.module.name, ScriptHook::Batch, result);
            true
        });
        if self.active.len() != before {
            self.aliases
                .retain(|_, path| self.active.contains_key(path));
        }
    }

    /// 单一纯批模块且没有其它命令时直接写 vec3 列，保留一次事务 revision。
    pub(super) fn try_apply_fast_vec3(&mut self, world: &mut World) -> Result<bool, String> {
        let mut path = None;
        for (candidate, batch) in &self.active {
            if batch.module.has_fast_vec3() {
                if path.is_some() {
                    return Ok(false);
                }
                path = Some(Rc::clone(candidate));
            }
        }
        let Some(path) = path else {
            return Ok(false);
        };
        let applied = {
            let batch = self.active.get(&path).expect("批模块仍在活动表");
            if let Some(((component, field), members, formula)) =
                batch.module.fast_vec3_formula_parts()
            {
                world.try_apply_batch_vec3_formula(members, component, field, formula)?
            } else {
                let Some(((component, field), members, values)) = batch.module.fast_vec3_parts()
                else {
                    return Ok(false);
                };
                world.try_apply_batch_vec3(members, component, field, values)?
            }
        };
        if applied {
            self.active
                .get_mut(&path)
                .expect("批模块仍在活动表")
                .module
                .clear_fast_vec3();
        }
        Ok(applied)
    }

    pub(super) fn materialize_fast_vec3(&mut self, commands: &mut Vec<Command>) {
        for batch in self.active.values_mut() {
            batch.module.materialize_fast_vec3(commands);
        }
    }

    pub(super) fn observe(&mut self) -> bool {
        let mut changed = false;
        for batch in self.active.values_mut() {
            changed |= batch.vm.observe();
        }
        changed
    }

    /// 候选均成功之前不切换批回调或逐实体环境。
    pub(super) fn prepare_reloads(
        &mut self,
        changed_only: bool,
        view: &Rc<RefCell<ScriptView>>,
        reports: &mut Reports,
    ) -> Result<Vec<(&mut ActiveBatch, Reload)>, String> {
        let mut pending = Vec::new();
        for batch in self.active.values_mut() {
            let name = &batch.module.name;
            let mut attempt = reports.attempt();
            if let Some(reload) = batch
                .vm
                .prepare_reload(
                    name,
                    changed_only,
                    view,
                    &batch.commands,
                    Some(&batch.base),
                    &mut attempt,
                )
                .map_err(|err| {
                    reports.record(
                        ScriptPhase::ReloadFailed,
                        None,
                        name,
                        batch.vm.trace(attempt.revision.as_deref()),
                        &err,
                    );
                    format!("批脚本 {name}：{err}")
                })?
            {
                pending.push((batch, reload));
            }
        }
        Ok(pending)
    }
}

impl ActiveBatch {
    pub(super) fn commit_reload(&mut self, mut reload: Reload, reports: &mut Reports) -> usize {
        self.module.update = reload.module.batch_update.take().expect("候选仍使用批回调");
        self.vm.commit_reload(reload);
        reports.record(
            ScriptPhase::Reloaded,
            None,
            &self.module.name,
            self.vm.trace(None),
            "",
        );
        self.module.members.len()
    }
}

fn read_source(path: &Path) -> Result<(String, Option<SourceStamp>), String> {
    let error = |err| format!("读取 {} 失败：{err}", path.display());
    let mut file = fs::File::open(path).map_err(error)?;
    // 先取已打开文件的版本，原子替换后的新文件不能被标记成已编译。
    let stamp = file.metadata().ok().map(SourceStamp::from);
    let mut source = String::new();
    file.read_to_string(&mut source).map_err(error)?;
    Ok((source, stamp))
}

fn initialize<T>(
    view: &Rc<RefCell<ScriptView>>,
    commands: &Commands,
    keep_effects: impl FnOnce(&T) -> bool,
    load: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    // UI setter 可能原地覆盖命令。候选失败后恢复此前待结算的内容。
    let previous = commands.borrow().clone();
    let mut keep = false;
    let result = ScriptView::initialize(
        view,
        |value| {
            keep = keep_effects(value);
            keep
        },
        load,
    );
    if !keep {
        *commands.borrow_mut() = previous;
    }
    result
}
