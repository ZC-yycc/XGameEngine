//! 编辑宿主共享的预制体写回事务。预览只读，提交时在项目锁内复核各文件原文。

mod impact;
use impact::Impact;
pub use impact::SharedInstance;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use xgc_base::EntityId;
use xgc_reflect::Registry;
use xgc_store::project::PrefabSceneChange;
use xgc_store::{
    load_world, load_world_with_bytes, save_prefab_if_unchanged, PrefabDefinition, PrefabLayer,
    ProjectSession, StoreError,
};
use xgc_world::{
    detach_prefab_sources, Applied, EntityData, Plan, PrefabInstance, World, WorldData,
};

use super::{
    projection::{Authoring, Bindings, Projection},
    PrefabChange, ProjectPrefabs,
};

/// 来源、草稿和涉及的场景原文共同定义一份计划。不允许在提交时换用新的资产内容。
pub struct PrefabApply {
    revision: u64,
    source: String,
    path: PathBuf,
    asset: String,
    writes_manifest: bool,
    changes: Vec<PrefabChange>,
    original: Vec<u8>,
    candidate: PrefabDefinition,
    members: usize,
    layers: Vec<PrefabLayer>,
    binding: Option<Bindings>,
    removed: BTreeSet<EntityId>,
    guards: Guards,
    impact: Impact,
}

enum Guards {
    Registered(Vec<SceneEdit>),
    Standalone { file: PathBuf, baseline: Vec<u8> },
}

/// 所有可失败的草稿构造都在写盘前完成。只有成功提交后才替换调用方的草稿和历史。
pub struct ApplyResult {
    pub members: usize,
    pub scene_bytes: Vec<u8>,
    pub world: Option<World>,
    pub added: Option<(Plan, Applied)>,
}

impl PrefabApply {
    pub fn prepare(
        project: Option<&ProjectSession>,
        scene: Option<&str>,
        file: &Path,
        baseline: &[u8],
        world: &World,
        selected: EntityId,
    ) -> Result<Self, String> {
        let source = &world
            .key(selected)
            .and_then(|key| world.get::<PrefabInstance>(key))
            .ok_or("选中的实体没有预制体来源")?
            .source;
        let (catalog, path) = if let Some(project) = project {
            if xgc_store::project::has_pending_prefab_apply(project.root())
                .map_err(|e| e.to_string())?
            {
                return Err("预制体事务尚未恢复，请重新打开工程再预览".into());
            }
            let catalog = ProjectPrefabs::new(project.root())?;
            let path = catalog.source_path(source)?;
            (catalog, path)
        } else {
            let path = super::canonical_prefab_path(Path::new(source))?;
            (super::standalone_catalog(&path)?, path)
        };
        let (saved, bytes) = load_world_with_bytes(file).map_err(|e| e.to_string())?;
        check_scene_baseline(baseline, &bytes)?;
        let registry = world.registry();
        let registry = project.map_or(&registry, |p| p.project_components().registry());
        let Projection {
            changes,
            members,
            candidate,
            binding,
            removed,
            layers,
            original,
        } = Authoring {
            catalog: &catalog,
            project,
            registry,
            world,
            selected,
            source,
        }
        .project_instance(&path, &saved)?;
        let mut impact = if catalog.root().join("project.xgc").is_file()
            || matches!(candidate, PrefabDefinition::Variant { .. })
        {
            Impact::read(&catalog, &path)?
        } else {
            Impact::default()
        };
        impact.preview(&catalog, &path, &candidate, registry)?;
        let active = scene
            .map(str::to_owned)
            .unwrap_or_else(|| file.display().to_string());
        impact.include(&catalog, &path, &active, &saved, false)?;
        impact.include(&catalog, &path, &active, &world.world_data(), true)?;
        let guards = if let (Some(project), Some(scene)) = (project, scene) {
            let current =
                ProjectSession::open(project.manifest_path()).map_err(|err| err.to_string())?;
            if current.manifest().native_plugins != project.manifest().native_plugins {
                return Err("native_plugins 声明已变；请重新打开项目".into());
            }
            let mut sources = if removed.is_empty() {
                None
            } else {
                Some(Sources::new(project.root(), &path)?)
            };
            let mut scenes = vec![SceneEdit::new(
                scene.to_owned(),
                file.to_owned(),
                bytes,
                saved,
                sources.as_mut(),
                &removed,
            )?];
            // 仅改字段也要核对共享范围，不能在确认时静默接纳其他场景的新实例。
            for other in current
                .manifest()
                .scene_catalog
                .files
                .iter()
                .map(|file| &file.world)
            {
                if other == scene {
                    continue;
                }
                let scene_path = current
                    .canonical_scene_path(other)
                    .map_err(|err| err.to_string())?;
                let (saved, bytes) =
                    load_world_with_bytes(&scene_path).map_err(|err| err.to_string())?;
                impact.include(&catalog, &path, other, &saved, false)?;
                scenes.push(SceneEdit::new(
                    other.clone(),
                    scene_path,
                    bytes,
                    saved,
                    sources.as_mut(),
                    &removed,
                )?);
            }
            Guards::Registered(scenes)
        } else {
            Guards::Standalone {
                file: file.to_owned(),
                baseline: bytes,
            }
        };
        Ok(Self {
            revision: world.revision(),
            source: source.clone(),
            asset: if project.is_some() {
                path.strip_prefix(catalog.root())
                    .map_err(|_| "预制体不在项目内")?
                    .to_string_lossy()
                    .replace('\\', "/")
            } else {
                path.display().to_string()
            },
            path,
            writes_manifest: project.is_some() && binding.is_some(),
            changes,
            original,
            candidate,
            members,
            layers,
            binding,
            removed,
            guards,
            impact,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// 项目内为规范相对路径，独立场景为实际来源路径。
    pub fn asset(&self) -> &str {
        &self.asset
    }

    pub fn changes(&self) -> &[PrefabChange] {
        &self.changes
    }

    pub fn is_variant(&self) -> bool {
        matches!(self.candidate, PrefabDefinition::Variant { .. })
    }

    /// 本次候选文件真正会保存的覆盖。编辑器据此区分继承与整表替换。
    pub fn variant_overrides(&self) -> &[xgc_world::PrefabFieldOverride] {
        match &self.candidate {
            PrefabDefinition::Variant { overrides, .. } => overrides,
            PrefabDefinition::Flat { .. } => &[],
        }
    }

    pub fn writes_manifest(&self) -> bool {
        self.writes_manifest
    }

    pub fn last_added_source(&self) -> Option<EntityId> {
        self.binding.as_ref().map(|binding| binding.last)
    }

    /// 未发生解绑的场景只复核原文，不属于写入目标。
    pub fn scene_writes(&self) -> impl Iterator<Item = (&str, &[EntityId])> {
        let scenes: &[SceneEdit] = match &self.guards {
            Guards::Registered(scenes) => scenes,
            Guards::Standalone { .. } => &[],
        };
        scenes
            .iter()
            .filter(|s| s.replacement.is_some())
            .map(|s| (s.scene.as_str(), s.detached.as_slice()))
    }

    pub fn members(&self) -> usize {
        self.members
    }

    pub fn added_source(&self) -> Option<EntityId> {
        self.binding.as_ref().map(|binding| binding.first)
    }

    pub fn removed_sources(&self) -> &BTreeSet<EntityId> {
        &self.removed
    }

    /// 传入历史副本。删除来源时一并清理旧快照，避免 Undo 把悬空关联带回草稿。
    pub fn commit(
        self,
        project: Option<&ProjectSession>,
        world: &World,
        history: &mut [&mut [EntityData]],
    ) -> Result<ApplyResult, String> {
        if world.revision() != self.revision {
            return Err("预制体 Apply 计划的世界版本已过期，请重新规划".into());
        }
        if let Some((path, error)) = self.blocked_variant() {
            return Err(format!(
                "Apply 后预制体变体 {} 无法解析：{error}",
                path.display()
            ));
        }
        let mut updated_world = None;
        let mut added = None;
        let active = match &self.guards {
            Guards::Registered(scenes) => {
                Some((scenes[0].scene.as_str(), scenes[0].path.as_path()))
            }
            Guards::Standalone { file, baseline } => {
                let bytes = std::fs::read(file).map_err(|e| format!("读取当前场景失败：{e}"))?;
                check_scene_baseline(baseline, &bytes)?;
                if super::canonical_prefab_path(&self.path)? != self.path {
                    return Err("预制体路径已变化，请重新规划".into());
                }
                None
            }
        };
        if let Some(binding) = &self.binding {
            let (next, plan, applied) = binding.apply(world)?;
            if let Some(project) = project {
                // 按预览的连续区间一次发行，提交冲突后也不回收，避免跨场景重用。
                project
                    .clone()
                    .claim_entity_ids(active, binding.first, binding.last, world.next_entity_id())
                    .map_err(|e| format!("预制体领号失败：{e}"))?;
            }
            updated_world = Some(next);
            added = Some((plan, applied));
        } else if !self.removed.is_empty() {
            let mut sources = project
                .map(|p| Sources::new(p.root(), &self.path))
                .transpose()?;
            let mut detach = |rows: &mut [EntityData]| match &mut sources {
                Some(s) => s.detach(rows, &self.removed),
                None => {
                    detach_prefab_sources(rows, &self.removed, |source| Ok(source == self.source))
                }
            };
            let mut draft = world.world_data();
            if !detach(&mut draft.entities)?.is_empty() {
                let mut next = world.empty_with_same_components();
                next.restore_world_data(&draft)?;
                updated_world = Some(next);
            }
            for state in history.iter_mut() {
                detach(state)?;
            }
        }
        let scenes = match &self.guards {
            Guards::Registered(scenes) => scenes,
            Guards::Standalone { baseline, .. } => {
                save_prefab_if_unchanged(
                    &self.path,
                    &self.candidate,
                    &self.original,
                    |root, target, bytes| {
                        // 另存为独立文件后仍可能引用项目资产，须在项目锁内复核原来的组件声明。
                        if let Some(project) = project {
                            project.ensure_native_plugins_unchanged()?;
                            if ProjectPrefabs::new(project.root())
                                .and_then(|p| p.source_path(&self.source))
                                .map_err(StoreError::Format)?
                                != target
                            {
                                return Err(StoreError::Format(
                                    "预制体来源已变，请重新规划".into(),
                                ));
                            }
                        }
                        let catalog = ProjectPrefabs::new(root).map_err(StoreError::Format)?;
                        super::variant::check_layers(
                            &catalog,
                            target,
                            bytes,
                            &self.layers,
                            &world.registry(),
                        )
                        .map_err(StoreError::Format)?;
                        check_dependencies(
                            root,
                            target,
                            bytes,
                            &self.removed,
                            &self.impact,
                            &world.registry(),
                            None,
                        )
                        .map_err(StoreError::Format)
                    },
                )
                .map_err(|err| format!("写回预制体失败：{err}"))?;
                return Ok(ApplyResult {
                    members: self.members,
                    scene_bytes: baseline.clone(),
                    world: updated_world,
                    added,
                });
            }
        };
        let project = project.ok_or("已登记场景缺少项目会话")?;
        let changes: Vec<_> = scenes.iter().map(SceneEdit::change).collect();
        let bytes = project
            .apply_prefab_if_unchanged(
                &self.path,
                &self.candidate,
                &self.original,
                &changes,
                |target, bytes, _| {
                    // Store 已逐项核对传入的场景。字段写回还须拒绝预览后新登记的场景。
                    if xgc_store::load_project(project.manifest_path())?
                        .scene_catalog
                        .files
                        .len()
                        != scenes.len()
                    {
                        return Err(StoreError::Format(
                            "登记场景已被外部修改，请重新预览".into(),
                        ));
                    }
                    let draft = ApplyDraft {
                        world,
                        scenes,
                        history,
                        source: &self.source,
                        layers: &self.layers,
                    };
                    check_dependencies(
                        project.root(),
                        target,
                        bytes,
                        &self.removed,
                        &self.impact,
                        project.project_components().registry(),
                        Some(draft),
                    )
                    .map_err(StoreError::Format)
                },
            )
            .map_err(|err| format!("写回预制体失败：{err}"))?;
        Ok(ApplyResult {
            members: self.members(),
            scene_bytes: bytes.into_iter().next().expect("活动场景排在首位"),
            world: updated_world,
            added,
        })
    }
}

fn check_scene_baseline(baseline: &[u8], bytes: &[u8]) -> Result<(), String> {
    if bytes != baseline {
        return Err("当前场景已被外部修改；请重新打开后再 Apply".into());
    }
    Ok(())
}

struct SceneEdit {
    scene: String,
    path: PathBuf,
    original: Vec<u8>,
    replacement: Option<WorldData>,
    detached: Vec<EntityId>,
}

impl SceneEdit {
    fn new(
        scene: String,
        path: PathBuf,
        original: Vec<u8>,
        mut data: WorldData,
        sources: Option<&mut Sources<'_>>,
        removed: &BTreeSet<EntityId>,
    ) -> Result<Self, String> {
        let detached = match sources {
            Some(sources) => sources.detach(&mut data.entities, removed)?,
            None => Vec::new(),
        };
        let replacement = (!detached.is_empty()).then_some(data);
        Ok(Self {
            scene,
            path,
            original,
            replacement,
            detached,
        })
    }

    fn change(&self) -> PrefabSceneChange<'_> {
        PrefabSceneChange {
            scene: &self.scene,
            path: &self.path,
            original: &self.original,
            replacement: self.replacement.as_ref(),
        }
    }
}

struct Sources<'a> {
    project: ProjectPrefabs,
    target: &'a Path,
    locations: HashMap<String, Option<PathBuf>>,
}

impl<'a> Sources<'a> {
    fn new(root: &Path, target: &'a Path) -> Result<Self, String> {
        Ok(Self {
            project: ProjectPrefabs::new(root)?,
            target,
            locations: HashMap::new(),
        })
    }

    fn path(&mut self, source: &str) -> Option<&Path> {
        if !self.locations.contains_key(source) {
            self.locations
                .insert(source.to_owned(), self.project.source_path(source).ok());
        }
        self.locations[source].as_deref()
    }

    fn detach(
        &mut self,
        entities: &mut [EntityData],
        removed: &BTreeSet<EntityId>,
    ) -> Result<Vec<EntityId>, String> {
        let target = self.target;
        detach_prefab_sources(entities, removed, |source| {
            Ok(self.path(source) == Some(target))
        })
    }
}

struct ApplyDraft<'a, 'h> {
    layers: &'a [PrefabLayer],
    world: &'a World,
    scenes: &'a [SceneEdit],
    history: &'a mut [&'h mut [EntityData]],
    source: &'a str,
}

fn check_dependencies(
    root: &Path,
    target: &Path,
    candidate: &[u8],
    removed: &BTreeSet<EntityId>,
    impact: &Impact,
    registry: &Registry,
    draft: Option<ApplyDraft<'_, '_>>,
) -> Result<(), String> {
    let mut sources = Sources::new(root, target)?;
    if let Some(draft) = &draft {
        if sources.project.source_path(draft.source)? != target {
            return Err("预制体来源已变，请重新规划".into());
        }
        super::variant::check_layers(&sources.project, target, candidate, draft.layers, registry)?;
    }
    let affected = impact.verify(&sources.project, target)?;
    impact
        .validate_dependents(&sources.project, target, candidate, registry)
        .map_err(|(path, error)| {
            format!("Apply 后预制体变体 {} 无法解析：{error}", path.display())
        })?;
    if !removed.is_empty() && !affected.is_empty() {
        let draft = draft.ok_or("结构性 Apply 缺少场景基准")?;
        check_variant_sources(&mut sources, &affected, removed, draft)?;
    }
    Ok(())
}

fn check_variant_sources(
    sources: &mut Sources<'_>,
    affected: &BTreeSet<PathBuf>,
    removed: &BTreeSet<EntityId>,
    draft: ApplyDraft<'_, '_>,
) -> Result<(), String> {
    // Store 已在同一把锁下核对各场景的登记、路径和字节。变体实例不能按普通资产删除关联。
    let mut matches = |source: &str| {
        Ok(sources
            .path(source)
            .is_some_and(|path| affected.contains(path)))
    };
    for scene in draft.scenes {
        let mut data = load_world(&scene.path).map_err(|err| err.to_string())?;
        if !detach_prefab_sources(&mut data.entities, removed, &mut matches)?.is_empty() {
            return Err(format!(
                "场景 {} 的预制体变体实例仍引用将删除的来源实体",
                scene.scene
            ));
        }
    }
    if !detach_prefab_sources(
        &mut draft.world.world_data().entities,
        removed,
        &mut matches,
    )?
    .is_empty()
    {
        return Err("当前草稿的预制体变体实例仍引用将删除的来源实体".into());
    }
    for state in draft.history.iter_mut() {
        if !detach_prefab_sources(state, removed, &mut matches)?.is_empty() {
            return Err("撤销/重做历史的预制体变体实例仍引用将删除的来源实体".into());
        }
    }
    Ok(())
}
