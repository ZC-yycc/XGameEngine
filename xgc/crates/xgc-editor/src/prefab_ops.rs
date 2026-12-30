//! 编辑器从原生预制体文件实例化，按选中实体的来源还原或写回。

mod apply;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use xgc_base::EntityId;
use xgc_host::prefab::{
    canonical_prefab_path, load_instance_prefab, load_standalone, ProjectPrefabs,
};
use xgc_reflect::ComponentId;
use xgc_world::{revert_prefab, revert_prefab_with_ids, Plan, PrefabInstance, World, WorldData};

use crate::EditorState;

/// 一起固定展开后的变体和持久来源。只比较文件名会漏掉基底改变或同路径换 GUID。
#[derive(PartialEq)]
pub(crate) struct PrefabSource {
    data: WorldData,
    source: String,
}

impl PrefabSource {
    pub(crate) fn preview(&self, state: &EditorState) -> Result<(World, Vec<EntityId>), String> {
        let mut scratch = state
            .project
            .as_ref()
            .map_or_else(World::new, |p| p.project_components().create_world());
        let (plan, _) = scratch.plan_prefab_instantiate(
            &self.data,
            &self.source,
            Some([0.; 3]),
            scratch.next_entity_id(),
        )?;
        scratch
            .apply(&plan)
            .map_err(|_| "Invalid prefab hierarchy")?;
        let members = scratch.entity_ids(None).collect();
        Ok((scratch, members))
    }
}

#[derive(PartialEq)]
pub(crate) struct MemberSource {
    pub path: PathBuf,
    pub source: String,
    pub member: u64,
    pub root: bool,
    pub current: xgc_reflect::Value,
}

impl EditorState {
    /// 针对一次明确的比较或确认重建目录。一个来源只解析一次，不跨两次操作复用磁盘结果。
    pub(crate) fn group_prefab_field_plan(
        &self,
        component: u32,
        field: &str,
    ) -> Result<(Vec<MemberSource>, Plan), String> {
        let ids = self.group();
        if ids.is_empty() || self.inspector_pin().is_some() {
            return Err("Select prefab instances again".into());
        }
        let project = self
            .project_root()
            .map(ProjectPrefabs::new)
            .transpose()
            .map_err(|_| "Check the project asset directory")?;
        let world = self.world();
        let component = ComponentId(component);
        let registry = self.component_registry();
        let mut sources = BTreeMap::new();
        let mut members = Vec::with_capacity(ids.len());
        for &id in ids {
            let link = self
                .prefab_instance(id)
                .filter(|p| !p.source.is_empty())
                .ok_or_else(|| format!("#{id} has no prefab source"))?;
            let source = &link.source;
            let (path, _) = match sources.entry(source.as_str()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let data = match &project {
                        Some(catalog) => catalog.load_instance(source, registry),
                        None => load_instance_prefab(None, source, registry),
                    }
                    .map_err(|_| {
                        format!("Cannot read the prefab for #{id}. Check the file and its GUID.")
                    })?;
                    entry.insert(data)
                }
            };
            members.push(MemberSource {
                path: path.clone(),
                source: source.clone(),
                member: link.source_id,
                root: link.root,
                current: world
                    .get_field(id, component, field)
                    .ok_or_else(|| format!("Missing field on #{id}"))?,
            });
        }
        let targets = ids
            .iter()
            .zip(&members)
            .map(|(&id, link)| (id, &sources[link.source.as_str()].1))
            .collect::<Vec<_>>();
        let plan = world
            .plan_prefab_field_reverts(&targets, component, field, registry)
            .map_err(|_| {
                "Cannot match this field on every source. Check the members and components."
            })?;
        Ok((members, plan))
    }

    pub fn instantiate_prefab_file(
        &mut self,
        path: &Path,
        position: Option<[f32; 3]>,
    ) -> Result<EntityId, String> {
        self.place_prefab(path, position, None)
    }

    pub(crate) fn read_prefab(&self, path: &Path) -> Result<PrefabSource, String> {
        if self.is_playing() {
            return Err("Stop Play before instantiating prefabs".to_string());
        }
        let (data, source) = match self.project_root() {
            Some(root) => {
                let project = ProjectPrefabs::new(root)?;
                let path = match path.to_str().filter(|text| text.starts_with("guid://")) {
                    Some(guid) => project.source_path(guid)?,
                    None => project.path(path)?,
                };
                project.load_for_instantiation(&path, self.component_registry())?
            }
            None => {
                let path = canonical_prefab_path(path)?;
                let source = path
                    .to_str()
                    .ok_or_else(|| format!("Prefab path is not valid UTF-8  {}", path.display()))?
                    .to_owned();
                (load_standalone(&path, self.component_registry())?, source)
            }
        };
        Ok(PrefabSource { data, source })
    }

    pub(crate) fn place_prefab(
        &mut self,
        path: &Path,
        position: Option<[f32; 3]>,
        expected: Option<&PrefabSource>,
    ) -> Result<EntityId, String> {
        let actual = self.read_prefab(path).map_err(|err| {
            if expected.is_some() {
                "Cannot reload prefab. Check the source and try again.".to_owned()
            } else {
                err
            }
        })?;
        if expected.is_some_and(|expected| expected != &actual) {
            return Err("Prefab changed. Start placement again.".into());
        }
        let PrefabSource { data, source } = actual;
        self.spawn_batch(|world, first| {
            world.plan_prefab_instantiate(&data, &source, position, first)
        })
        .map_err(|err| {
            if expected.is_some() {
                "Cannot place prefab. Check scene and project changes.".to_owned()
            } else {
                err
            }
        })
    }

    pub(crate) fn can_revert_prefab(&self) -> bool {
        self.selected.is_some_and(|id| self.can_revert_at(id))
    }

    pub(crate) fn can_revert_at(&self, id: EntityId) -> bool {
        !self.is_playing()
            && self
                .prefab_instance(id)
                .is_some_and(|instance| !instance.source.is_empty())
    }

    pub fn revert_selected_prefab(&mut self) -> Result<usize, String> {
        if self.is_playing() {
            return Err("Stop Play before reverting prefabs".to_string());
        }
        let (selected, source) = self.selected_prefab_source()?;
        let (_, data) =
            load_instance_prefab(self.project_root(), source, self.component_registry())?;
        let before = self.world.world_data();
        let mapping = match &mut self.project {
            Some(project) => {
                revert_prefab_with_ids(&mut self.world, &data, selected, |local, count| {
                    project
                        .reserve_entity_ids(count, local)
                        .map_err(|err| err.to_string())
                })
            }
            None => revert_prefab(&mut self.world, &data, selected),
        }?;
        self.record_undo(before);
        if !mapping.iter().any(|(_, instance)| *instance == selected) {
            self.selected = mapping.iter().find_map(|(_, instance)| {
                self.prefab_instance(*instance)
                    .is_some_and(|meta| meta.root)
                    .then_some(*instance)
            });
        }
        Ok(mapping.len())
    }

    /// 与 Inspector 的普通字段编辑共用世界事务和编辑器撤销历史。
    pub fn revert_prefab_field(
        &mut self,
        entity: EntityId,
        component: u32,
        field: &str,
    ) -> Result<bool, String> {
        let (_, plan) = self.prefab_field_plan(entity, component, field)?;
        if plan.is_empty() {
            return Ok(false);
        }
        self.apply_edit_plan(&plan)?;
        Ok(true)
    }

    pub(crate) fn prefab_field_plan(
        &self,
        entity: EntityId,
        component: u32,
        field: &str,
    ) -> Result<(PathBuf, Plan), String> {
        if self.is_playing() {
            return Err("Stop Play before reverting fields".into());
        }
        let source = &self
            .prefab_instance(entity)
            .ok_or("Entity has no prefab source")?
            .source;
        let registry = self.component_registry();
        let (path, data) = load_instance_prefab(self.project_root(), source, registry)?;
        let plan = self.world.plan_prefab_field_revert(
            &data,
            entity,
            ComponentId(component),
            field,
            registry,
        )?;
        Ok((path, plan))
    }

    pub(crate) fn can_apply_prefab(&self) -> bool {
        self.file.is_some() && self.can_revert_prefab()
    }

    fn selected_prefab_source(&self) -> Result<(EntityId, &str), String> {
        let selected = self.selected.ok_or("No entity selected")?;
        let source = &self
            .prefab_instance(selected)
            .ok_or("Selected entity has no prefab source")?
            .source;
        Ok((selected, source))
    }

    fn prefab_instance(&self, entity: EntityId) -> Option<&PrefabInstance> {
        self.world.get(self.world.key(entity)?)
    }
}
