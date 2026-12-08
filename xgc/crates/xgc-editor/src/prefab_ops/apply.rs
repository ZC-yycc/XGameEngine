//! Apply 的项目提交边界。只有当前草稿接收新增来源关联，场景磁盘只同步已删关联。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use xgc_base::EntityId;
use xgc_reflect::Registry;
use xgc_store::project::PrefabSceneChange;
use xgc_store::{
    is_prefab_path, load_prefab, load_prefab_with_bytes, load_world, load_world_with_bytes,
    save_prefab_if_unchanged, PrefabDefinition, ProjectSession, StoreError,
};
use xgc_world::{
    apply_prefab_values, detach_prefab_sources, plan_prefab_apply, Command, ComponentData,
    EntityData, World, WorldData,
};

use super::ProjectPrefabs;
use crate::{EditorState, HistoryEntry, SceneFile};

impl EditorState {
    /// 从选中实例写回来源资产。项目提交可新增一个叶节点或删除完整来源分支。
    pub fn apply_selected_prefab(&mut self) -> Result<usize, String> {
        if self.is_playing() {
            return Err("Play 期间不能 Apply 预制体".into());
        }
        let file = self.file.as_ref().ok_or("请先保存场景再 Apply 预制体")?;
        let (selected, path) = self.selected_prefab_path()?;
        if let (Some(project), Some(scene)) = (&self.project, &self.scene) {
            // 用最新清单枚举全部登记场景，但草稿的组件声明仍由已打开的会话约束。
            let current =
                ProjectSession::open(project.manifest_path()).map_err(|err| err.to_string())?;
            if current.manifest().native_plugins != project.manifest().native_plugins {
                return Err("native_plugins 声明已变；请重新打开项目".into());
            }
            project
                .recover_prefab_apply()
                .map_err(|err| err.to_string())?;
            let (asset, original) = load_apply_asset(&path)?;
            let (saved, bytes) =
                load_world_with_bytes(&file.path).map_err(|err| err.to_string())?;
            check_scene_baseline(file, &bytes)?;
            let plan = plan_prefab_apply(&self.world, &saved, &asset, selected)?;
            let removed = plan.removed_sources().clone();
            let minimum = plan.source_id_minimum();
            let mut sources = if removed.is_empty() {
                None
            } else {
                Some(Sources::new(project.root(), &path)?)
            };
            let mut scenes = vec![SceneEdit::new(
                scene.clone(),
                file.path.clone(),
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
                    let (saved, bytes) =
                        load_world_with_bytes(&path).map_err(|err| err.to_string())?;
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

            let source_id = if let Some(minimum) = minimum {
                // 来源 ID 归资产所有。CAS 失败也不能把已发行的号还给项目。
                let ids = project
                    .clone()
                    .reserve_entity_ids(1, minimum)
                    .map_err(|err| format!("新增预制体叶节点领号失败：{err}"))?;
                Some(EntityId::from_raw(ids.start))
            } else {
                None
            };
            let (candidate, binding) = plan.finish(source_id)?;
            let mut updated_world = None;
            let mut new_undo = None;
            let mut detached_history = None;
            if let Some((entity, binding)) = binding {
                let before = self.world.world_data();
                let mut world = self.world.empty_with_same_components();
                world.restore_world_data(&before)?;
                let bind = world.plan(vec![Command::AddComponent {
                    entity,
                    component: ComponentData::from_component(&binding),
                }]);
                world
                    .apply(&bind)
                    .map_err(|err| format!("无法添加预制体来源关联：{err:?}"))?;
                updated_world = Some(world);
                new_undo = Some(before);
            } else if let Some(sources) = &mut sources {
                let mut draft = self.world.world_data();
                if sources.detach(&mut draft.entities, &removed)? {
                    let mut world = self.world.empty_with_same_components();
                    world.restore_world_data(&draft)?;
                    updated_world = Some(world);
                }
                let mut undo = self.undo.clone();
                let mut redo = self.redo.clone();
                for state in undo.iter_mut().chain(&mut redo) {
                    // 撤销能还原旧实体，其来源关联已经随资产删除。
                    sources.detach(state.entities_mut(), &removed)?;
                }
                detached_history = Some((undo, redo));
            }

            let changes: Vec<_> = scenes.iter().map(SceneEdit::change).collect();
            let bytes = project
                .apply_prefab_if_unchanged(
                    &path,
                    &candidate,
                    &original,
                    &changes,
                    |target, bytes, _| {
                        let draft = detached_history.as_mut().map(|(undo, redo)| ApplyDraft {
                            world: &self.world,
                            scenes: &scenes,
                            undo,
                            redo,
                        });
                        check_dependencies(
                            project.root(),
                            target,
                            bytes,
                            &removed,
                            project.project_components().registry(),
                            draft,
                        )
                        .map_err(StoreError::Format)
                    },
                )
                .map_err(|err| format!("写回预制体失败：{err}"))?;
            self.file.as_mut().expect("活动场景已经保存").bytes =
                bytes.into_iter().next().expect("活动场景排在首位");
            if let Some(world) = updated_world {
                self.world = world;
            }
            if let Some(before) = new_undo {
                self.record_undo(before);
                self.dirty = true;
            }
            if let Some((undo, redo)) = detached_history {
                self.undo = undo;
                self.redo = redo;
            }
            Ok(candidate.entities.len())
        } else {
            let (asset, expected) = load_apply_asset(&path)?;
            let candidate = apply_prefab_values(&self.world, &asset, selected)?;
            let bytes =
                std::fs::read(&file.path).map_err(|err| format!("读取当前场景失败：{err}"))?;
            check_scene_baseline(file, &bytes)?;
            save_prefab_if_unchanged(&path, &candidate, &expected, |root, target, bytes| {
                // 另存只解除场景登记，写回项目预制体仍须在锁内核对草稿的组件声明。
                if let Some(project) = &self.project {
                    project.ensure_native_plugins_unchanged()?;
                }
                check_dependencies(
                    root,
                    target,
                    bytes,
                    &BTreeSet::new(),
                    self.component_registry(),
                    None,
                )
                .map_err(StoreError::Format)
            })
            .map_err(|err| format!("写回预制体失败：{err}"))?;
            Ok(candidate.entities.len())
        }
    }
}

fn load_apply_asset(path: &Path) -> Result<(WorldData, Vec<u8>), String> {
    let (definition, bytes) =
        load_prefab_with_bytes(path).map_err(|err| format!("读取预制体失败：{err}"))?;
    if matches!(&definition, PrefabDefinition::Variant { .. }) {
        return Err("预制体变体暂不支持 Apply".into());
    }
    let asset = definition.into_flat().map_err(|err| err.to_string())?;
    Ok((asset, bytes))
}

fn check_scene_baseline(file: &SceneFile, bytes: &[u8]) -> Result<(), String> {
    if bytes != file.bytes {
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

struct ApplyDraft<'a> {
    world: &'a World,
    scenes: &'a [SceneEdit],
    undo: &'a mut [HistoryEntry],
    redo: &'a mut [HistoryEntry],
}

fn check_dependencies(
    root: &Path,
    target: &Path,
    candidate: &[u8],
    removed: &BTreeSet<EntityId>,
    registry: &Registry,
    draft: Option<ApplyDraft<'_>>,
) -> Result<(), String> {
    let mut sources = Sources::new(root, target)?;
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
    draft: ApplyDraft<'_>,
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
    for state in draft.undo.iter_mut().chain(draft.redo) {
        if detach_prefab_sources(state.entities_mut(), removed, &mut matches)? {
            return Err("撤销/重做历史的预制体变体实例仍引用将删除的来源实体".into());
        }
    }
    Ok(())
}
