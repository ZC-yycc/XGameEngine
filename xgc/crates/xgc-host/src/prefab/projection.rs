//! 把场景里刚挂接的独立实例投影成资产内引用。先在副本上绑定，再复用既有 Apply
//! 投影本地字段差异，避免把整棵子树烘成一组不再继承的普通行。

use super::{preview, PrefabChange, ProjectPrefabs};
use std::collections::BTreeSet;
use std::path::Path;
use xgc_base::EntityId;
use xgc_store::{
    decode_prefab, encode_prefab, NestedPrefab, PrefabDefinition, PrefabLayer, PrefabOp,
    ProjectSession, ResolvedPrefab, StoreError,
};
use xgc_world::{
    plan_prefab_apply, Command, Component, ComponentData, PrefabInstance, Registry, World,
    WorldData,
};

pub(super) struct Bindings {
    pub first: EntityId,
    pub last: EntityId,
    commands: Vec<Command>,
}

impl Bindings {
    pub fn apply(
        &self,
        world: &World,
    ) -> Result<(World, xgc_world::Plan, xgc_world::Applied), String> {
        let mut next = world.empty_with_same_components();
        next.restore_world_data(&world.world_data())?;
        let plan = next.plan(self.commands.clone());
        let applied = next
            .apply(&plan)
            .map_err(|err| format!("无法绑定预制体来源：{err:?}"))?;
        Ok((next, plan, applied))
    }
}

pub(super) struct Projection {
    pub changes: Vec<PrefabChange>,
    pub candidate: PrefabDefinition,
    pub members: usize,
    pub binding: Option<Bindings>,
    pub removed: BTreeSet<EntityId>,
    pub layers: Vec<PrefabLayer>,
    pub original: Vec<u8>,
}

pub(super) struct Authoring<'a> {
    pub catalog: &'a ProjectPrefabs,
    pub project: Option<&'a ProjectSession>,
    pub registry: &'a Registry,
    pub world: &'a World,
    pub selected: EntityId,
    pub source: &'a str,
}

impl Authoring<'_> {
    fn start(&self, minimum: EntityId) -> Result<EntityId, String> {
        match self.project {
            Some(project) => project
                .authoring_entity_id_start(minimum)
                .map_err(|e| e.to_string()),
            None => Ok(minimum),
        }
    }

    pub fn project_instance(&self, path: &Path, saved: &WorldData) -> Result<Projection, String> {
        let mut asset = self.catalog.load(path, self.registry)?;
        if self.project.is_some()
            && asset
                .variant_source
                .as_ref()
                .is_some_and(|guid| guid != self.source)
        {
            return Err("预制体变体必须使用其自身的 GUID 作为实例来源".into());
        }
        let original = asset.layers[0].bytes.clone();
        // 挂载会替换展开结果。预览基准必须取自挂载前的资产。
        let before = preview::members(&asset.world, self.registry)?;
        let mounting = self.mount(&mut asset)?;
        let staged;
        let world = if let Some(bind) = &mounting {
            staged = bind.apply(self.world)?.0;
            &staged
        } else {
            self.world
        };
        let plan = plan_prefab_apply(world, saved, &asset.world, self.selected)?;
        let removed = plan.removed_sources().clone();
        if mounting.is_some() && (!removed.is_empty() || plan.source_id_minimum().is_some()) {
            return Err("请分开提交挂载和其他实体增删".into());
        }
        let first = plan
            .source_id_minimum()
            .map(|id| self.start(id))
            .transpose()?;
        let (candidate, leaf) = plan.finish(first)?;
        let binding = leaf
            .map(|(entity, link)| {
                let first = EntityId::from_raw(link.source_id);
                Bindings {
                    first,
                    last: first,
                    commands: vec![Command::AddComponent {
                        entity,
                        component: ComponentData::from_component(&link),
                    }],
                }
            })
            .or(mounting);
        let members = candidate.entities.len();
        let changes = preview::changes(before, &candidate, self.registry)?;
        let candidate = super::variant::definition(self.catalog, &asset, candidate, self.registry)?;
        Ok(Projection {
            changes,
            candidate,
            members,
            binding,
            removed,
            layers: asset.layers.into_iter().skip(1).collect(),
            original,
        })
    }

    fn mount(&self, asset: &mut ResolvedPrefab) -> Result<Option<Bindings>, String> {
        if asset.variant_source.is_none() {
            return Ok(None);
        }
        let Some(child) = self.world.prefab_attachment(self.selected)? else {
            return Ok(None);
        };
        let path = if self.project.is_some() {
            self.catalog.source_path(&child.source)?
        } else {
            self.catalog.path(Path::new(&child.source))?
        };
        let guid = self.catalog.catalog.unique_reference_for_path(&path)?;
        let minimum = self.world.next_entity_id().raw().max(asset.world.next_id);
        let first = self.start(EntityId::from_raw(minimum))?;
        let mut members = Vec::new();
        let mut commands = Vec::new();
        let mut last = first;
        for (inner, id) in child.members {
            last = EntityId::from_raw(
                first
                    .raw()
                    .checked_add(members.len() as u64)
                    .ok_or("挂载来源 ID 已耗尽")?,
            );
            last.validate().map_err(|e| e.to_string())?;
            members.push((inner, last));
            let mut data = self.world.entity_data(id).ok_or("挂载成员缺失")?;
            let link = data
                .components
                .iter_mut()
                .find(|c| c.component == PrefabInstance::ID)
                .ok_or("挂载成员缺少来源")?;
            *link = ComponentData::from_component(&PrefabInstance {
                source: self.source.into(),
                source_id: last.raw(),
                root: false,
            });
            commands.push(Command::Replace { data });
        }
        let target = &asset.layers[0].path;
        let mut definition = decode_prefab(&asset.layers[0].bytes).map_err(|e| e.to_string())?;
        let PrefabDefinition::Variant { structure, .. } = &mut definition else {
            return Err("挂载需要变体".into());
        };
        structure.push(PrefabOp::Mount {
            nested: NestedPrefab {
                guid,
                parent: child.parent,
                members,
            },
        });
        let bytes = encode_prefab(&definition).map_err(|e| e.to_string())?;
        *asset = self
            .catalog
            .resolve(target, self.registry, |path| {
                if path == target {
                    return Ok(bytes.clone());
                }
                if let Some(layer) = asset.layers.iter().find(|layer| layer.path == path) {
                    return Ok(layer.bytes.clone());
                }
                std::fs::read(path).map_err(StoreError::Io)
            })
            .map_err(|e| e.to_string())?;
        Ok(Some(Bindings {
            first,
            last,
            commands,
        }))
    }
}
