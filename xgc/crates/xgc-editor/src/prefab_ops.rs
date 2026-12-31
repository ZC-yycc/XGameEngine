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

use crate::{
    resource_ops::{restore::Resources, Binding},
    EditorState,
};
use xgc_reflect::Value;
use xgc_world::{Command, Component, Script};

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
    pub field: xgc_world::PrefabFieldMatch,
    // 列表中可能有重复项。即使目标值没变，其他槽位重排后也须再次确认。
    mounts: Option<(Vec<String>, Vec<String>)>,
}

pub(crate) struct FieldReview {
    pub sources: Vec<MemberSource>,
    pub plan: Plan,
    pub resources: Option<Resources>,
}

impl FieldReview {
    pub fn matches(&self, fresh: &Self) -> bool {
        self.sources == fresh.sources
            && self.resources == fresh.resources
            && self.plan.commands == fresh.plan.commands
            && self.plan.base_revision == fresh.plan.base_revision
    }
}

fn field_binding(component: u32, field: &str) -> Option<Binding> {
    if component == xgc_world::LodGroup::ID.0
        && field.starts_with("levels[")
        && field.ends_with("].model")
    {
        return Some(Binding::Model);
    }
    let b = Binding::from_component(component)?;
    if b == Binding::Script(None) {
        let index = field
            .strip_prefix("paths[")?
            .strip_suffix(']')?
            .parse()
            .ok()?;
        let exact = Binding::Script(Some(index));
        return (exact.field_path() == field).then_some(exact);
    }
    (field == b.field()).then_some(b)
}

impl EditorState {
    /// 针对一次明确的比较或确认重建目录。一个来源只解析一次，不跨两次操作复用磁盘结果。
    pub(crate) fn prefab_field_plan(
        &self,
        ids: &[EntityId],
        component: u32,
        field: &str,
    ) -> Result<FieldReview, String> {
        if self.is_playing() {
            return Err("Stop Play before reverting fields".into());
        }
        if ids.is_empty() {
            return Err("Select prefab instances again".into());
        }
        let slot = field_binding(component, field);
        let mut script_fields = BTreeMap::new();
        let mut scripts = Vec::new();
        let project = self
            .project_root()
            .map(ProjectPrefabs::new)
            .transpose()
            .map_err(|_| "Check the project asset directory")?;
        let world = self.world();
        let component = ComponentId(component);
        let registry = self.component_registry();
        let mut sources = BTreeMap::new();
        let mut links = Vec::with_capacity(ids.len());
        for &id in ids {
            let link = self
                .prefab_instance(id)
                .filter(|p| !p.source.is_empty())
                .ok_or_else(|| format!("#{id} has no prefab source"))?;
            let source = &link.source;
            let (path, data) = match sources.entry(source.as_str()) {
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
            let mounts = if let Some(Binding::Script(Some(index))) = slot {
                let local = world
                    .key(id)
                    .and_then(|k| world.get::<Script>(k))
                    .ok_or("Missing script list")?;
                let source = world
                    .prefab_script_paths(data, id)
                    .map_err(|_| format!("Cannot match the script list on #{id}."))?;
                let next = source
                    .get(index)
                    .ok_or_else(|| format!("No source script in slot {} for #{id}.", index + 1))?;
                let current = local
                    .paths
                    .get(index)
                    .ok_or_else(|| format!("Missing {field} on #{id}"))?;
                script_fields.insert(
                    id,
                    xgc_world::PrefabFieldMatch {
                        local: field.into(),
                        source: field.into(),
                        current: Value::String(current.clone()),
                        source_event: None,
                        source_lod: None,
                    },
                );
                if current != next {
                    scripts.push(Command::SetField {
                        entity: id,
                        component,
                        field: field.into(),
                        value: Value::String(next.clone()),
                    });
                }
                Some((local.paths.clone(), source))
            } else {
                None
            };
            links.push((id, link, path.clone(), mounts));
        }
        let (mut plan, mut fields) = if matches!(slot, Some(Binding::Script(Some(_)))) {
            (world.plan(scripts), script_fields)
        } else {
            let targets = links
                .iter()
                .map(|(id, link, _, _)| (*id, &sources[link.source.as_str()].1))
                .collect::<Vec<_>>();
            world
                .plan_prefab_field_reverts(&targets, component, field, registry)
                .map_err(|_| {
                    if component==xgc_world::LodGroup::ID{
                        if field.ends_with(".model"){
                            "Check for one LOD level at this exact distance on each side."
                        }else{
                            "Check for one LOD level with this model on each side."
                        }
                    }else if matches!(component,xgc_world::AnimationState::ID|xgc_world::AnimationLayers::ID) {
                        "Check source layers, state names, parameters, duplicate transitions, weights and durations."
                    } else if component == xgc_world::Animator::ID && field.starts_with("events[") {
                        if field.ends_with(".name") {
                            "Check for one event at this exact time on each side and a nonempty source name."
                        } else {
                            "Check for one event with this name on each side."
                        }
                    } else { "Cannot match this field on every source. Check the members and components." }
                })?
        };
        if !plan.is_valid() {
            return Err("Cannot restore all fields. Compare again.".into());
        }
        let mut members = Vec::with_capacity(links.len());
        for (id, link, path, mounts) in links {
            members.push(MemberSource {
                path,
                source: link.source.clone(),
                member: link.source_id,
                root: link.root,
                field: fields.remove(&id).ok_or("Cannot match the selection")?,
                mounts,
            });
        }
        let resources = slot
            .map(|slot| Resources::read(self, project.as_ref(), ids, &members, slot, &mut plan))
            .transpose()?;
        Ok(FieldReview {
            sources: members,
            plan,
            resources,
        })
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
        let plan = self.prefab_field_plan(&[entity], component, field)?.plan;
        if plan.is_empty() {
            return Ok(false);
        }
        self.apply_edit_plan(&plan)?;
        Ok(true)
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
