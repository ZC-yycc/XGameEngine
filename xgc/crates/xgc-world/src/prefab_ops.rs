//! 预制体实例化、还原与写回，共用来源身份和父链映射。

mod apply;
mod branch;
mod field_revert;
mod overrides;

pub use apply::{detach_prefab_sources, plan_prefab_apply, PrefabApplyPlan};
pub use branch::SceneBranch;
pub use overrides::{apply_prefab_overrides, PrefabFieldOverride};

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use xgc_base::EntityId;

use crate::{
    Command, Component, ComponentData, EntityData, GlobalTransform, Parent, Plan, PrefabInstance,
    Transform, Value, World, WorldData,
};

/// 为预制体分配新 ID，返回按资产 ID 排序的映射。
pub fn instantiate_prefab(
    world: &mut World,
    prefab: &WorldData,
    source: Option<&str>,
) -> Result<Vec<(EntityId, EntityId)>, String> {
    instantiate_prefab_with_ids(world, prefab, source, local_ids)
}

/// 项目编辑器在应用 Spawn 之前先提交同一批新 ID 的高水位。
pub fn instantiate_prefab_with_ids(
    world: &mut World,
    prefab: &WorldData,
    source: Option<&str>,
    reserve: impl FnOnce(EntityId, usize) -> Result<Range<u64>, String>,
) -> Result<Vec<(EntityId, EntityId)>, String> {
    let (plan, mapping) = instantiation_plan(world, prefab, source, None, reserve)?;
    apply_plan(world, &plan, "预制体")?;
    Ok(mapping.into_iter().collect())
}

impl World {
    /// 只读构造摆放事务。项目可用清单水位预览新 ID，在提交边界再持久化。
    pub fn plan_prefab_instantiate(
        &self,
        prefab: &WorldData,
        source: &str,
        position: Option<[f32; 3]>,
        first_id: EntityId,
    ) -> Result<(Plan, EntityId), String> {
        let root = prefab
            .entities
            .iter()
            .find(|entity| !has_parent(entity))
            .ok_or("预制体没有根实体")?;
        let placement = position.map(|position| (root.id, position));
        let (plan, mapping) =
            instantiation_plan(self, prefab, Some(source), placement, |_, count| {
                local_ids(first_id, count)
            })?;
        Ok((plan, mapping[&root.id]))
    }

    /// 只读构造整树 Revert 事务，返回计划、按资产 ID 排序的映射和实例根。
    /// 已有成员按来源 ID 认回原实体；只有新增成员从 `first_id` 起领号，提交前不预留项目 ID。
    pub fn plan_prefab_revert(
        &self,
        prefab: &WorldData,
        selected: EntityId,
        first_id: EntityId,
    ) -> Result<PrefabRevertPlan, String> {
        let (plan, mapping, root) = revert_plan(self, prefab, selected, |_, count| {
            local_ids(first_id, count)
        })?;
        Ok((plan, mapping.into_iter().collect(), root))
    }
}

/// 只读整树 Revert 事务：计划、按资产 ID 排序的来源→实体映射、实例根。
pub type PrefabRevertPlan = (Plan, Vec<(EntityId, EntityId)>, EntityId);

fn instantiation_plan(
    world: &World,
    prefab: &WorldData,
    source: Option<&str>,
    placement: Option<(EntityId, [f32; 3])>,
    reserve: impl FnOnce(EntityId, usize) -> Result<Range<u64>, String>,
) -> Result<(Plan, BTreeMap<EntityId, EntityId>), String> {
    let mapping = map_entities(world, prefab, &BTreeMap::new(), reserve)?;
    let mut entities = Vec::with_capacity(prefab.entities.len());
    for entity in &prefab.entities {
        let mut data = entity.clone().with_id(mapping[&entity.id]);
        remap_parent(&mut data, &mapping);
        if let Some(source) = source {
            data.components
                .push(ComponentData::from_component(&instance_data(
                    entity, source,
                )));
        }
        if let Some((root, position)) = placement {
            if entity.id == root {
                place_root(&mut data, position)?;
            }
        }
        entities.push(data);
    }
    if placement.is_some() {
        rebuild_globals(&mut entities, Some(world), &[], None)?;
    }
    let commands = entities
        .into_iter()
        .map(|data| Command::Spawn { data })
        .collect();
    Ok((world.plan(commands), mapping))
}

fn place_root(data: &mut EntityData, position: [f32; 3]) -> Result<(), String> {
    if position.iter().any(|value| !value.is_finite()) {
        return Err("预制体摆放位置必须是有限值".into());
    }
    let transform = data
        .components
        .iter_mut()
        .find(|component| component.component == Transform::ID)
        .ok_or("预制体实例根没有 Transform")?;
    // 保留原字段供构造器检查，只改本次摆放指定的位置。
    read_component::<Transform>(transform)?;
    let value = Value::Vec3(position.map(f64::from));
    if let Some((_, old)) = transform
        .fields
        .iter_mut()
        .find(|(name, _)| name == "position")
    {
        *old = value;
    } else {
        transform.fields.push(("position".into(), value));
    }
    Ok(())
}

/// 用映射重写父引用，保留指向映射外实体的引用。
pub fn remap_parent(data: &mut EntityData, mapping: &BTreeMap<EntityId, EntityId>) {
    for component in &mut data.components {
        if component.component == crate::Actions::ID {
            for (name, value) in &mut component.fields {
                if name != "bindings" {
                    continue;
                }
                if let Value::List(rows) = value {
                    for row in rows {
                        if let Value::Struct(fields) = row {
                            if let Some(Value::Entity(raw)) = fields.get_mut("target") {
                                if let Some(mapped) = mapping.get(&EntityId::from_raw(*raw)) {
                                    *raw = mapped.raw();
                                }
                            }
                        }
                    }
                }
            }
        }
        if component.component != Parent::ID {
            continue;
        }
        for (field, value) in &mut component.fields {
            if let ("entity", Value::Entity(raw)) = (field.as_str(), value) {
                if let Some(mapped) = mapping.get(&EntityId::from_raw(*raw)) {
                    *raw = mapped.raw();
                }
            }
        }
    }
}

/// 仅还原选中实体所属的实例，返回按资产 ID 排序的映射。
/// 已有实体按来源 ID 保留场景 ID；实例根保留场景中的局部变换和外部父节点。
pub fn revert_prefab(
    world: &mut World,
    prefab: &WorldData,
    selected: EntityId,
) -> Result<Vec<(EntityId, EntityId)>, String> {
    revert_prefab_with_ids(world, prefab, selected, local_ids)
}

/// 只为 Revert 新增的成员发号，已有来源仍映射到原实例 ID。
pub fn revert_prefab_with_ids(
    world: &mut World,
    prefab: &WorldData,
    selected: EntityId,
    reserve: impl FnOnce(EntityId, usize) -> Result<Range<u64>, String>,
) -> Result<Vec<(EntityId, EntityId)>, String> {
    let (plan, mapping, _root) = revert_plan(world, prefab, selected, reserve)?;
    apply_plan(world, &plan, "预制体 Revert")?;
    Ok(mapping.into_iter().collect())
}

/// Revert 的唯一规划内核：编辑器在项目事务里领号，无头入口先只读预览、提交时再领号。
fn revert_plan(
    world: &World,
    prefab: &WorldData,
    selected: EntityId,
    reserve: impl FnOnce(EntityId, usize) -> Result<Range<u64>, String>,
) -> Result<(Plan, BTreeMap<EntityId, EntityId>, EntityId), String> {
    let (root, instance) = find_root(world, selected)?;
    let current = instance_entities(world, root, instance)?;
    let old_root_source = EntityId::from_raw(instance.source_id);
    let mut asset_roots = prefab.entities.iter().filter(|entity| !has_parent(entity));
    let first_root = asset_roots
        .next()
        .ok_or_else(|| "预制体没有根实体".to_string())?;
    let retained_root = if first_root.id == old_root_source {
        first_root
    } else {
        asset_roots
            .find(|entity| entity.id == old_root_source)
            .unwrap_or(first_root)
    };
    let root_data = world
        .entity_data(root)
        .ok_or_else(|| format!("无法读取预制体实例根：{root}"))?;
    let mapping = map_entities(world, prefab, &current, reserve)?;
    let mut entities = Vec::with_capacity(prefab.entities.len());
    for entity in &prefab.entities {
        let mut data = entity.clone().with_id(mapping[&entity.id]);
        remap_parent(&mut data, &mapping);
        data.components
            .retain(|component| component.component != PrefabInstance::ID);
        data.components
            .push(ComponentData::from_component(&instance_data(
                entity,
                &instance.source,
            )));
        if entity.id == retained_root.id {
            // 同一个外部父节点下保留局部 TRS，即可精确保留摆放，无需分解世界矩阵。
            data.components
                .retain(|component| component.component != Transform::ID);
            data.components.extend(
                root_data
                    .components
                    .iter()
                    .filter(|component| matches!(component.component, Parent::ID | Transform::ID))
                    .cloned(),
            );
        }
        entities.push(data);
    }
    let removed: Vec<_> = current
        .into_iter()
        .filter_map(|(source_id, entity)| (!mapping.contains_key(&source_id)).then_some(entity))
        .collect();
    rebuild_globals(&mut entities, Some(world), &removed, None)?;
    let commands = entities
        .into_iter()
        .map(|data| {
            if world.key(data.id).is_some() {
                Command::Replace { data }
            } else {
                Command::Spawn { data }
            }
        })
        .chain(
            removed
                .into_iter()
                .map(|entity| Command::Despawn { entity }),
        )
        .collect();
    Ok((world.plan(commands), mapping, root))
}

fn local_ids(start: EntityId, count: usize) -> Result<Range<u64>, String> {
    let count = u64::try_from(count).map_err(|_| "预制体所需的实体 ID 已耗尽")?;
    let end = start
        .raw()
        .checked_add(count)
        .ok_or("预制体所需的实体 ID 已耗尽")?;
    Ok(start.raw()..end)
}

fn map_entities(
    world: &World,
    prefab: &WorldData,
    current: &BTreeMap<EntityId, EntityId>,
    reserve: impl FnOnce(EntityId, usize) -> Result<Range<u64>, String>,
) -> Result<BTreeMap<EntityId, EntityId>, String> {
    if prefab.entities.is_empty() {
        return Err("预制体为空".to_string());
    }
    let mut seen = BTreeSet::new();
    let mut needed = 0;
    for entity in &prefab.entities {
        entity.id.validate().map_err(|error| error.to_string())?;
        if !seen.insert(entity.id) {
            return Err(format!("预制体实体 ID 重复：{}", entity.id));
        }
        // 项目预留器可能落盘，作者组件必须在分配永久 ID 之前可构造。
        world.validate_prefab_project_components(entity)?;
        needed += usize::from(!current.contains_key(&entity.id));
    }
    let local = world.next_entity_id();
    let mut available = if needed == 0 {
        0..0
    } else {
        let ids = reserve(local, needed)?;
        if ids.start < local.raw() || ids.end.checked_sub(ids.start) != Some(needed as u64) {
            return Err("预制体获得的实体 ID 区间不合法".into());
        }
        ids
    };
    // 沿原文件顺序分配，提交 Spawn 时再推进场景自己的运行时游标。
    Ok(prefab
        .entities
        .iter()
        .map(|entity| {
            let target = current.get(&entity.id).copied().unwrap_or_else(|| {
                EntityId::from_raw(available.next().expect("已为新增成员分配 ID"))
            });
            (entity.id, target)
        })
        .collect())
}

fn find_root(world: &World, selected: EntityId) -> Result<(EntityId, &PrefabInstance), String> {
    let source = world
        .key(selected)
        .and_then(|key| world.get::<PrefabInstance>(key))
        .ok_or_else(|| format!("所选实体不属于预制体实例：{selected}"))?
        .source
        .as_str();
    let mut entity = selected;
    let mut visited = HashSet::new();
    while visited.insert(entity) {
        let Some(key) = world.key(entity) else { break };
        let Some(instance) = world.get::<PrefabInstance>(key) else {
            break;
        };
        if instance.source != source {
            break;
        }
        if instance.root {
            return Ok((entity, instance));
        }
        let Some(parent) = world.get::<Parent>(key) else {
            break;
        };
        entity = parent.entity;
    }
    Err(format!("找不到所选实体的预制体实例根：{selected}"))
}

fn instance_entities(
    world: &World,
    root: EntityId,
    instance: &PrefabInstance,
) -> Result<BTreeMap<EntityId, EntityId>, String> {
    let mut children: HashMap<EntityId, Vec<(EntityId, EntityId)>> = HashMap::new();
    // 即便两份同源实例互为父子，另一个实例根也会截断遍历。
    world.for_each2::<PrefabInstance, Parent>(|key, child, parent| {
        if !child.root && child.source == instance.source {
            if let Some(id) = world.entity(key) {
                children
                    .entry(parent.entity)
                    .or_default()
                    .push((EntityId::from_raw(child.source_id), id));
            }
        }
    });
    let mut pending = vec![(EntityId::from_raw(instance.source_id), root)];
    let mut current = BTreeMap::new();
    while let Some((source_id, id)) = pending.pop() {
        if current.insert(source_id, id).is_some() {
            return Err(format!("预制体实例内的来源实体 ID 重复：{source_id}"));
        }
        if let Some(children) = children.remove(&id) {
            pending.extend(children);
        }
    }
    Ok(current)
}

fn instance_data(entity: &EntityData, source: &str) -> PrefabInstance {
    PrefabInstance {
        source: source.to_string(),
        source_id: entity.id.raw(),
        root: !has_parent(entity),
    }
}

fn has_parent(data: &EntityData) -> bool {
    data.components
        .iter()
        .any(|component| component.component == Parent::ID)
}

#[derive(Clone, Copy)]
struct LocalPose {
    transform: Transform,
    parent: Option<EntityId>,
}

fn rebuild_globals(
    entities: &mut [EntityData],
    world: Option<&World>,
    removed: &[EntityId],
    preserved_root: Option<EntityId>,
) -> Result<(), String> {
    // 视口直接读全局变换，场景实例与资产各自按所在空间的父链重算。
    let mut globals = HashMap::new();
    let mut poses: HashMap<_, _> = removed.iter().map(|&id| (id, None)).collect();
    for entity in entities.iter() {
        let mut has_global = false;
        let mut transform = Transform::default();
        let mut parent = None;
        for component in &entity.components {
            match component.component {
                GlobalTransform::ID => {
                    // 覆写派生值前仍校验原字段，让损坏的资产不能借编辑隐藏。
                    let global = read_component::<GlobalTransform>(component)?;
                    if Some(entity.id) == preserved_root {
                        globals.insert(entity.id, global);
                    }
                    has_global = true;
                }
                Transform::ID => transform = read_component(component)?,
                Parent::ID => parent = Some(read_component::<Parent>(component)?.entity),
                _ => {}
            }
        }
        poses.insert(
            entity.id,
            has_global.then_some(LocalPose { transform, parent }),
        );
    }

    let mut chain = Vec::new();
    let mut visited = HashSet::new();
    for entity in entities {
        if Some(entity.id) == preserved_root {
            continue;
        }
        let Some(component) = entity
            .components
            .iter_mut()
            .find(|component| component.component == GlobalTransform::ID)
        else {
            continue;
        };
        visited.clear();
        let mut ancestor = Some(entity.id);
        let mut parent_global = None;
        while let Some(id) = ancestor {
            if let Some(&global) = globals.get(&id) {
                parent_global = Some(global);
                break;
            }
            let pose = match poses.get(&id) {
                Some(&pose) => pose,
                None => world.and_then(|world| live_pose(world, id)),
            };
            let Some(pose) = pose else { break };
            if !visited.insert(id) {
                return Err(format!("预制体父链存在循环：{id}"));
            }
            chain.push((id, pose.transform));
            ancestor = pose.parent;
        }
        while let Some((id, local)) = chain.pop() {
            let global = match parent_global {
                Some(parent) => GlobalTransform::compose(&parent, &local),
                None => GlobalTransform::from_local(&local),
            };
            // 局部值可表示时，合成仍可能溢出。不要发布无法重新加载的组件字段。
            if global
                .position
                .iter()
                .chain(&global.rotation)
                .chain(&global.scale)
                .any(|value| !value.is_finite())
            {
                return Err(format!("预制体实体 {id} 的全局变换超出有限范围"));
            }
            globals.insert(id, global);
            parent_global = Some(global);
        }

        let global = &globals[&entity.id];
        for field in GlobalTransform::fields() {
            let value = global.get_field(field.name).expect("全局变换字段必须可读");
            if let Some((_, slot)) = component
                .fields
                .iter_mut()
                .find(|(name, _)| name == field.name)
            {
                *slot = value;
            } else {
                component.fields.push((field.name.to_string(), value));
            }
        }
    }
    Ok(())
}

fn read_component<T: Component>(data: &ComponentData) -> Result<T, String> {
    let mut component = T::default_value();
    for (name, value) in &data.fields {
        component.set_field(name, value)?;
    }
    Ok(component)
}

fn live_pose(world: &World, id: EntityId) -> Option<LocalPose> {
    let key = world.key(id)?;
    world.get::<GlobalTransform>(key)?;
    Some(LocalPose {
        transform: world.get::<Transform>(key).copied().unwrap_or_default(),
        parent: world.get::<Parent>(key).map(|parent| parent.entity),
    })
}

fn apply_plan(world: &mut World, plan: &Plan, operation: &str) -> Result<(), String> {
    if !plan.is_valid() {
        return Err(format!("{operation}计划无效：{:?}", plan.diagnostics));
    }
    world
        .apply(plan)
        .map(|_| ())
        .map_err(|diagnostics| format!("{operation}应用失败：{diagnostics:?}"))
}

/// 场景里的独立子实例在 Apply 后才开始使用外层的来源。这里只读识别边界，
/// 不能提前覆盖原关联，否则预览失败或撤销时就无法取回原来的实例。
pub struct PrefabAttachment {
    pub parent: EntityId,
    pub source: String,
    pub members: BTreeMap<EntityId, EntityId>,
}

impl World {
    pub fn prefab_attachment(
        &self,
        selected: EntityId,
    ) -> Result<Option<PrefabAttachment>, String> {
        let (root, instance) = find_root(self, selected)?;
        let outer: BTreeMap<_, _> = instance_entities(self, root, instance)?
            .into_iter()
            .map(|(source, id)| (id, source))
            .collect();
        let mut attachments = Vec::new();
        self.for_each2::<PrefabInstance, Parent>(|key, link, parent| {
            if link.root {
                if let (Some(&parent), Some(id)) = (outer.get(&parent.entity), self.entity(key)) {
                    attachments.push((parent, id));
                }
            }
        });
        let [(parent, id)] = attachments.as_slice() else {
            if attachments.is_empty() {
                return Ok(None);
            }
            return Err("一次 Apply 只能挂载一个独立实例".into());
        };
        let (child, link) = find_root(self, *id)?;
        if child == root {
            return Err("不能把实例挂到自身".into());
        }
        Ok(Some(PrefabAttachment {
            parent: *parent,
            source: link.source.clone(),
            members: instance_entities(self, child, link)?,
        }))
    }
}
