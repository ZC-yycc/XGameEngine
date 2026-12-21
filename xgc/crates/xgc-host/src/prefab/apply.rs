//! 编辑宿主共享的预制体写回事务。预览只读，提交时在项目锁内复核各文件原文。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use xgc_base::EntityId;
use xgc_reflect::Registry;
use xgc_store::project::PrefabSceneChange;
use xgc_store::{
    is_prefab_path, load_prefab, load_prefab_with_bytes, load_world, load_world_with_bytes,
    save_prefab_if_unchanged, PrefabDefinition, PrefabLayer, ProjectSession, StoreError,
};
use xgc_world::{
    detach_prefab_sources, plan_prefab_apply, Applied, Command, ComponentData, EntityData, Plan,
    PrefabInstance, World, WorldData,
};

use super::ProjectPrefabs;

/// 来源、草稿和涉及的场景原文共同定义一份计划。不允许在提交时换用新的资产内容。
pub struct PrefabApply {
    revision: u64,
    source: String,
    path: PathBuf,
    original: Vec<u8>,
    candidate: PrefabDefinition,
    members: usize,
    layers: Vec<PrefabLayer>,
    binding: Option<(EntityId, PrefabInstance)>,
    removed: BTreeSet<EntityId>,
    guards: Guards,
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
        let (Some(project), Some(scene)) = (project, scene) else {
            let path = match project {
                Some(project) => ProjectPrefabs::new(project.root())?.source_path(source)?,
                None => super::canonical_prefab_path(Path::new(source))?,
            };
            let (asset, original) = load_apply_asset(&path)?;
            let (saved, bytes) = load_world_with_bytes(file).map_err(|err| err.to_string())?;
            check_scene_baseline(baseline, &bytes)?;
            let plan = plan_prefab_apply(world, &saved, &asset, selected)?;
            let source_id = match (project, plan.source_id_minimum()) {
                (Some(project), Some(minimum)) => Some(
                    project
                        .authoring_entity_id_start(minimum)
                        .map_err(|err| err.to_string())?,
                ),
                (_, source_id) => source_id,
            };
            let removed = plan.removed_sources().clone();
            let (candidate, binding) = plan.finish(source_id)?;
            return Ok(Self {
                revision: world.revision(),
                source: source.clone(),
                path,
                original,
                members: candidate.entities.len(),
                candidate: PrefabDefinition::Flat { world: candidate },
                binding,
                removed,
                layers: Vec::new(),
                guards: Guards::Standalone {
                    file: file.to_owned(),
                    baseline: bytes,
                },
            });
        };
        let current =
            ProjectSession::open(project.manifest_path()).map_err(|err| err.to_string())?;
        if current.manifest().native_plugins != project.manifest().native_plugins {
            return Err("native_plugins 声明已变；请重新打开项目".into());
        }
        let catalog = ProjectPrefabs::new(project.root())?;
        let path = catalog.source_path(source)?;
        let registry = project.project_components().registry();
        let asset = catalog.load(&path, registry)?;
        if asset
            .variant_source
            .as_ref()
            .is_some_and(|guid| guid != source)
        {
            return Err("预制体变体必须使用其自身的 GUID 作为实例来源".into());
        }
        let (saved, bytes) = load_world_with_bytes(file).map_err(|err| err.to_string())?;
        check_scene_baseline(baseline, &bytes)?;
        let plan = plan_prefab_apply(world, &saved, &asset.world, selected)?;
        let removed = plan.removed_sources().clone();
        let minimum = plan.source_id_minimum();
        if asset.variant_source.is_some() && (minimum.is_some() || !removed.is_empty()) {
            return Err("变体字段 Apply 不能增删来源实体".into());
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
        if minimum.is_some() || !removed.is_empty() {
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
                let path = current
                    .canonical_scene_path(other)
                    .map_err(|err| err.to_string())?;
                let (saved, bytes) = load_world_with_bytes(&path).map_err(|err| err.to_string())?;
                scenes.push(SceneEdit::new(
                    other.clone(),
                    path,
                    bytes,
                    saved,
                    sources.as_mut(),
                    &removed,
                )?);
            }
        }
        // 与实例化共用只读水位。其他作者抢先领号时必须重新预览，不能静默换号。
        let source_id = minimum
            .map(|id| project.authoring_entity_id_start(id))
            .transpose()
            .map_err(|err| err.to_string())?;
        let (candidate, binding) = plan.finish(source_id)?;
        let members = candidate.entities.len();
        let candidate = super::variant::definition(&catalog, &asset, candidate, registry)?;
        let mut layers = asset.layers;
        let original = layers.remove(0).bytes;
        Ok(Self {
            revision: world.revision(),
            source: source.clone(),
            path,
            original,
            candidate,
            members,
            layers,
            binding,
            removed,
            guards: Guards::Registered(scenes),
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn members(&self) -> usize {
        self.members
    }

    pub fn added_source(&self) -> Option<EntityId> {
        self.binding
            .as_ref()
            .map(|(_, link)| EntityId::from_raw(link.source_id))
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
        let scenes = match &self.guards {
            Guards::Registered(scenes) => scenes,
            Guards::Standalone { file, baseline } => {
                let bytes =
                    std::fs::read(file).map_err(|err| format!("读取当前场景失败：{err}"))?;
                check_scene_baseline(baseline, &bytes)?;
                if super::canonical_prefab_path(&self.path)? != self.path {
                    return Err("预制体路径已变化，请重新规划".into());
                }
                let candidate = self.candidate.into_flat().map_err(|err| err.to_string())?;
                // 独立场景没有项目级领号器，但 `plan_prefab_apply` 已按当前世界和资产
                // 高水位给新增叶节点分配了不冲突的来源 ID。资产写回成功后同步草稿中的
                // 来源组件，删除来源则只解除当前文件里的关联，行为与登记场景一致。
                let mut updated_world = None;
                let mut added = None;
                if self.binding.is_some() || !self.removed.is_empty() {
                    let mut next = world.empty_with_same_components();
                    next.restore_world_data(&world.world_data())?;
                    if let Some((entity, binding)) = &self.binding {
                        if let Some(project) = project {
                            let id = EntityId::from_raw(binding.source_id);
                            project
                                .clone()
                                .claim_entity_ids(None, id, id, world.next_entity_id())
                                .map_err(|err| format!("新增预制体叶节点领号失败：{err}"))?;
                        }
                        let bind = next.plan(vec![Command::AddComponent {
                            entity: *entity,
                            component: ComponentData::from_component(binding),
                        }]);
                        let applied = next
                            .apply(&bind)
                            .map_err(|err| format!("无法添加预制体来源关联：{err:?}"))?;
                        added = Some((bind, applied));
                    }
                    if !self.removed.is_empty() {
                        let mut draft = next.world_data();
                        detach_prefab_sources(&mut draft.entities, &self.removed, |source| {
                            Ok(source == self.source)
                        })?;
                        next.restore_world_data(&draft)?;
                    }
                    updated_world = Some(next);
                }
                save_prefab_if_unchanged(
                    &self.path,
                    &candidate,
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
                        check_dependencies(
                            root,
                            target,
                            bytes,
                            &self.removed,
                            &world.registry(),
                            None,
                        )
                        .map_err(StoreError::Format)
                    },
                )
                .map_err(|err| format!("写回预制体失败：{err}"))?;
                return Ok(ApplyResult {
                    members: self.members,
                    scene_bytes: bytes,
                    world: updated_world,
                    added,
                });
            }
        };
        let project = project.ok_or("已登记场景缺少项目会话")?;
        let mut updated_world = None;
        let mut added = None;
        if let Some((entity, binding)) = &self.binding {
            let mut next = world.empty_with_same_components();
            next.restore_world_data(&world.world_data())?;
            let bind = next.plan(vec![Command::AddComponent {
                entity: *entity,
                component: ComponentData::from_component(binding),
            }]);
            let applied = next
                .apply(&bind)
                .map_err(|err| format!("无法添加预制体来源关联：{err:?}"))?;
            updated_world = Some(next);
            added = Some((bind, applied));
            // 只发行一次。即使后续原文比对失败也不回收已经发行的号。
            let active = &scenes[0];
            let id = EntityId::from_raw(binding.source_id);
            project
                .clone()
                .claim_entity_ids(
                    Some((&active.scene, &active.path)),
                    id,
                    id,
                    world.next_entity_id(),
                )
                .map_err(|err| format!("新增预制体叶节点领号失败：{err}"))?;
        } else if !self.removed.is_empty() {
            let mut sources = Sources::new(project.root(), &self.path)?;
            let mut draft = world.world_data();
            if sources.detach(&mut draft.entities, &self.removed)? {
                let mut next = world.empty_with_same_components();
                next.restore_world_data(&draft)?;
                updated_world = Some(next);
            }
            for state in history.iter_mut() {
                sources.detach(state, &self.removed)?;
            }
        }
        let changes: Vec<_> = scenes.iter().map(SceneEdit::change).collect();
        let bytes = project
            .apply_prefab_if_unchanged(
                &self.path,
                &self.candidate,
                &self.original,
                &changes,
                |target, bytes, _| {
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

fn load_apply_asset(path: &Path) -> Result<(WorldData, Vec<u8>), String> {
    let (definition, bytes) =
        load_prefab_with_bytes(path).map_err(|err| format!("读取预制体失败：{err}"))?;
    if matches!(&definition, PrefabDefinition::Variant { .. }) {
        return Err("变体 Apply 需要已登记的项目场景".into());
    }
    let asset = definition.into_flat().map_err(|err| err.to_string())?;
    Ok((asset, bytes))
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
        let replacement = match sources {
            Some(sources) => sources.detach(&mut data.entities, removed)?.then_some(data),
            None => None,
        };
        Ok(Self {
            scene,
            path,
            original,
            replacement,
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
    ) -> Result<bool, String> {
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
    let prefabs = xgc_asset::find_files(sources.project.root(), is_prefab_path)
        .map_err(|err| format!("读取项目预制体失败：{err}"))?;
    let mut dependents = BTreeMap::<PathBuf, Vec<PathBuf>>::new();
    let mut nested_sources = BTreeMap::<PathBuf, PathBuf>::new();
    for path in prefabs {
        let path = sources.project.path(&path)?;
        if path == target {
            continue;
        }
        match load_prefab(&path)
            .map_err(|err| format!("读取预制体 {} 失败：{err}", path.display()))?
        {
            PrefabDefinition::Flat { mut world } if !removed.is_empty() => {
                let direct = detach_prefab_sources(&mut world.entities, removed, |source| {
                    let Some(link) = sources.path(source) else {
                        return Ok(false);
                    };
                    if link == target {
                        return Ok(true);
                    }
                    if !nested_sources.contains_key(link) {
                        nested_sources.insert(link.to_path_buf(), path.clone());
                    }
                    Ok(false)
                })?;
                if direct {
                    return Err(format!("预制体 {} 仍引用将删除的来源实体", path.display()));
                }
            }
            PrefabDefinition::Flat { .. } => {}
            PrefabDefinition::Variant { base, .. } => {
                // 无法唯一定位的基引用已失效。候选只改资产字节，不能改变这条边。
                if let Ok(base) = sources.project.base_path(&base) {
                    dependents.entry(base).or_default().push(path);
                }
            }
        }
    }

    let mut affected = BTreeSet::new();
    let mut pending = vec![target.to_path_buf()];
    while let Some(base) = pending.pop() {
        for variant in dependents.remove(&base).into_iter().flatten() {
            sources
                .project
                .resolve(&variant, registry, |path| {
                    if path == target {
                        Ok(candidate.to_vec())
                    } else {
                        std::fs::read(path).map_err(StoreError::Io)
                    }
                })
                .map_err(|err| {
                    format!("Apply 后预制体变体 {} 无法解析：{err}", variant.display())
                })?;
            pending.push(variant.clone());
            affected.insert(variant);
        }
    }
    if !removed.is_empty() && !affected.is_empty() {
        if let Some(path) = affected.iter().find_map(|path| nested_sources.get(path)) {
            return Err(format!(
                "预制体 {} 的变体来源仍引用将删除的来源实体",
                path.display()
            ));
        }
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
        if detach_prefab_sources(&mut data.entities, removed, &mut matches)? {
            return Err(format!(
                "场景 {} 的预制体变体实例仍引用将删除的来源实体",
                scene.scene
            ));
        }
    }
    if detach_prefab_sources(
        &mut draft.world.world_data().entities,
        removed,
        &mut matches,
    )? {
        return Err("当前草稿的预制体变体实例仍引用将删除的来源实体".into());
    }
    for state in draft.history.iter_mut() {
        if detach_prefab_sources(state, removed, &mut matches)? {
            return Err("撤销/重做历史的预制体变体实例仍引用将删除的来源实体".into());
        }
    }
    Ok(())
}
