//! 挂载点的外层 ID 必须随资产持久化。按遍历位置临时编号会让 Revert 认错同源的另一份实例。

use super::*;
use xgc_world::{
    remap_parent, Component, ComponentData, ComponentId, EntityData, Parent, PrefabInstance,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NestedPrefab {
    pub guid: String,
    pub parent: EntityId,
    /// 每项是（内层源 ID，外层源 ID）。必须覆盖完整内层，不能靠 zip 截断。
    pub members: Vec<(EntityId, EntityId)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PrefabOp {
    Add {
        entity: EntityData,
    },
    Remove {
        source_id: EntityId,
    },
    Reparent {
        source_id: EntityId,
        parent: EntityId,
    },
    AddComponent {
        source_id: EntityId,
        component: ComponentData,
    },
    RemoveComponent {
        source_id: EntityId,
        component: ComponentId,
    },
    Mount {
        nested: NestedPrefab,
    },
}

impl PrefabDefinition {
    pub fn dependencies(&self) -> Vec<&str> {
        match self {
            Self::Flat { .. } => Vec::new(),
            Self::Variant {
                base, structure, ..
            } => std::iter::once(base.as_str())
                .chain(structure.iter().filter_map(|op| match op {
                    PrefabOp::Mount { nested } => Some(nested.guid.as_str()),
                    _ => None,
                }))
                .collect(),
        }
    }

    pub fn owned_ids(&self) -> BTreeSet<EntityId> {
        match self {
            Self::Flat { world } => world.entities.iter().map(|e| e.id).collect(),
            Self::Variant { structure, .. } => {
                let mut ids = BTreeSet::new();
                for op in structure {
                    match op {
                        PrefabOp::Add { entity } => {
                            ids.insert(entity.id);
                        }
                        PrefabOp::Mount { nested } => {
                            ids.extend(nested.members.iter().map(|pair| pair.1))
                        }
                        _ => {}
                    }
                }
                ids
            }
        }
    }

    pub(crate) fn changes_ids(&self, other: &Self) -> Result<bool> {
        match (self, other) {
            (Self::Flat { .. }, Self::Flat { .. }) => Ok(self.owned_ids() != other.owned_ids()),
            (
                Self::Variant {
                    base: a,
                    structure: before,
                    ..
                },
                Self::Variant {
                    base: b,
                    structure: after,
                    ..
                },
            ) if a == b => {
                let identity = |op: &&PrefabOp| {
                    matches!(
                        op,
                        PrefabOp::Mount { .. } | PrefabOp::Add { .. } | PrefabOp::Remove { .. }
                    )
                };
                Ok(before
                    .iter()
                    .filter(identity)
                    .ne(after.iter().filter(identity)))
            }
            _ => Err(StoreError::Format(
                "Apply 不能改变预制体类型或基资产".into(),
            )),
        }
    }
}

#[derive(Clone)]
pub(super) struct Expansion {
    pub world: WorldData,
    pub sources: BTreeMap<EntityId, Vec<(String, EntityId)>>,
    // 继承链中已经删除的来源也不能在后续层上重新使用。
    issued: BTreeSet<EntityId>,
}

impl Expansion {
    pub fn flat(world: WorldData) -> Self {
        let sources: BTreeMap<_, _> = world.entities.iter().map(|e| (e.id, Vec::new())).collect();
        Self {
            issued: sources.keys().copied().collect(),
            sources,
            world,
        }
    }

    pub fn extend(
        &mut self,
        ops: &[PrefabOp],
        nested: &BTreeMap<&str, &Self>,
    ) -> std::result::Result<(), String> {
        if ops.is_empty() {
            return Ok(());
        }
        let root = self
            .world
            .entities
            .iter()
            .find(|e| parent(e).is_none())
            .ok_or("预制体基资产没有根实体")?
            .id;
        let mut rows = BTreeMap::new();
        let mut order = Vec::new();
        for row in std::mem::take(&mut self.world.entities) {
            order.push(row.id);
            if rows.insert(row.id, row).is_some() {
                return Err("基资产实体 ID 重复".into());
            }
        }
        for op in ops {
            let mut append = |row: EntityData,
                              chain: Vec<(String, EntityId)>,
                              rows: &mut BTreeMap<EntityId, EntityData>|
             -> std::result::Result<(), String> {
                let id = row.id;
                id.validate().map_err(|e| e.to_string())?;
                if !self.issued.insert(id) {
                    return Err(format!("预制体来源 ID 重复：{id}"));
                }
                if parent(&row).is_none()
                    || row
                        .components
                        .iter()
                        .any(|c| c.component == PrefabInstance::ID)
                {
                    return Err(format!("新增实体 {id} 必须有父源且不能携带场景来源"));
                }
                order.push(id);
                self.world.next_id = self.world.next_id.max(id.raw() + 1);
                self.sources.insert(id, chain);
                rows.insert(id, row);
                Ok(())
            };
            match op {
                PrefabOp::Add { entity } => append(entity.clone(), vec![], &mut rows)?,
                PrefabOp::Remove { source_id } => {
                    if *source_id == root || rows.remove(source_id).is_none() {
                        return Err(format!("无法删除根或不存在的来源：{source_id}"));
                    }
                    self.sources.remove(source_id);
                }
                PrefabOp::Reparent { source_id, parent } => {
                    if !rows.contains_key(parent) {
                        return Err(format!("父源不存在：{parent}"));
                    }
                    let link = member(&mut rows, *source_id)?
                        .components
                        .iter_mut()
                        .find(|c| c.component == Parent::ID)
                        .ok_or("不能重挂资产根")?;
                    *link = ComponentData::from_component(&Parent { entity: *parent });
                }
                PrefabOp::AddComponent {
                    source_id,
                    component,
                } => {
                    let row = member(&mut rows, *source_id)?;
                    let id = component.component;
                    if matches!(id, Parent::ID | PrefabInstance::ID)
                        || row.components.iter().any(|c| c.component == id)
                    {
                        return Err(format!("来源 {source_id} 的组件 {id} 已存在或不可直接添加"));
                    }
                    row.components.push(component.clone());
                }
                PrefabOp::RemoveComponent {
                    source_id,
                    component,
                } => {
                    let row = member(&mut rows, *source_id)?;
                    if matches!(*component, Parent::ID | PrefabInstance::ID) {
                        return Err("不能移除父链或实例来源".into());
                    }
                    let i = row
                        .components
                        .iter()
                        .position(|c| c.component == *component)
                        .ok_or_else(|| format!("来源 {source_id} 缺少组件 {component}"))?;
                    row.components.remove(i);
                }
                PrefabOp::Mount { nested: mount } => {
                    let inner = nested[mount.guid.as_str()];
                    let map: BTreeMap<_, _> = mount.members.iter().copied().collect();
                    if map.len() != mount.members.len()
                        || map.keys().ne(inner.sources.keys())
                        || map.is_empty()
                    {
                        return Err(format!("嵌套资产 {} 的源 ID 映射重复或不完整", mount.guid));
                    }
                    if !rows.contains_key(&mount.parent) {
                        return Err(format!("挂载父源不存在：{}", mount.parent));
                    }
                    let mut roots = 0;
                    for row in &inner.world.entities {
                        let mut data = row.clone().with_id(map[&row.id]);
                        if let Some(link) = parent(row) {
                            let Some((_, xgc_world::Value::Entity(id))) =
                                link.fields.iter().find(|(name, _)| name == "entity")
                            else {
                                return Err("嵌套父源无效".into());
                            };
                            if !map.contains_key(&EntityId::from_raw(*id)) {
                                return Err("嵌套父源越界".into());
                            }
                            remap_parent(&mut data, &map);
                        } else {
                            roots += 1;
                            data.components.push(ComponentData::from_component(&Parent {
                                entity: mount.parent,
                            }));
                        }
                        let mut chain = vec![(mount.guid.clone(), row.id)];
                        chain.extend_from_slice(&inner.sources[&row.id]);
                        append(data, chain, &mut rows)?;
                    }
                    if roots != 1 {
                        return Err("嵌套资产必须恰有一个根实体".into());
                    }
                }
            }
        }
        self.world.entities = order
            .into_iter()
            .filter_map(|id| rows.remove(&id))
            .collect();
        Ok(())
    }
}

fn parent(row: &EntityData) -> Option<&ComponentData> {
    row.components.iter().find(|c| c.component == Parent::ID)
}
fn member(
    rows: &mut BTreeMap<EntityId, EntityData>,
    id: EntityId,
) -> std::result::Result<&mut EntityData, String> {
    rows.get_mut(&id)
        .ok_or_else(|| format!("来源实体不存在：{id}"))
}
