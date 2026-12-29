//! 比较资产空间中的来源和实际投影。根摆放、外部父级与派生坐标不参与作者差异。
use std::collections::{BTreeMap, BTreeSet};
use xgc_base::EntityId;
use xgc_reflect::{Component, ComponentId, Registry, Value};
use xgc_world::{ComponentData, GlobalTransform, Name, Parent, World, WorldData};

/// 结构和字段统一按源 ID 排序，同一份差异供编辑器和协议展示。
#[derive(Debug)]
pub enum PrefabChange {
    Member {
        source_id: EntityId,
        name: String,
        parent: Option<EntityId>,
        added: bool,
    },
    Component {
        source_id: EntityId,
        component: String,
        fields: Vec<(String, Value)>,
        added: bool,
    },
    Field {
        source_id: EntityId,
        component: String,
        path: String,
        before: Value,
        after: Value,
    },
}

/// 层级标记与写回预览共用来源默认值、组件增删和嵌套字段差异。
pub fn instance_overrides(
    world: &World,
    prefab: &WorldData,
    selected: EntityId,
    registry: &Registry,
) -> Result<Vec<PrefabChange>, String> {
    let projected = world.project_prefab_overrides(prefab, selected)?;
    changes(members(prefab, registry)?, &projected, registry)
}

type Components = BTreeMap<ComponentId, ComponentData>;
type Members = BTreeMap<EntityId, Components>;

pub(super) fn members(data: &WorldData, registry: &Registry) -> Result<Members, String> {
    // 文件可省略默认值。使用同一套注册表补齐后比较，避免把默认字段列成编辑。
    let mut world = World::with_project_registry(registry).map_err(|e| e.to_string())?;
    world.restore_world_data(data)?;
    Ok(world
        .world_data()
        .entities
        .into_iter()
        .map(|row| {
            let components = row
                .components
                .into_iter()
                .filter(|c| c.component != GlobalTransform::ID)
                .map(|c| (c.component, c))
                .collect();
            (row.id, components)
        })
        .collect())
}

fn member(source_id: EntityId, components: &Components, added: bool) -> PrefabChange {
    let field = |id, key: &str| {
        components
            .get(&id)?
            .fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, v)| v)
    };
    let name = match field(Name::ID, "value") {
        Some(Value::String(name)) => name.clone(),
        _ => String::new(),
    };
    let parent = match field(Parent::ID, "entity") {
        Some(Value::Entity(id)) => Some(EntityId::from_raw(*id)),
        _ => None,
    };
    PrefabChange::Member {
        source_id,
        name,
        parent,
        added,
    }
}

pub(super) fn changes(
    before: Members,
    candidate: &WorldData,
    registry: &Registry,
) -> Result<Vec<PrefabChange>, String> {
    let after = members(candidate, registry)?;
    let mut result = Vec::new();
    let empty = Components::new();
    for &source_id in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        let old = before.get(&source_id);
        let new = after.get(&source_id);
        match (old, new) {
            (None, Some(row)) => result.push(member(source_id, row, true)),
            (Some(row), None) => result.push(member(source_id, row, false)),
            _ => {}
        }
        let (old, new) = (old.unwrap_or(&empty), new.unwrap_or(&empty));
        for &id in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
            let schema = registry
                .get(id)
                .ok_or_else(|| format!("未注册的组件 {}", id.0))?;
            match (old.get(&id), new.get(&id)) {
                (Some(a), Some(b)) => {
                    for ((_, from), (name, to)) in a.fields.iter().zip(&b.fields) {
                        super::variant::diff(name, from, to, &mut |path, before, after| {
                            result.push(PrefabChange::Field {
                                source_id,
                                component: schema.name.clone(),
                                path,
                                before: before.clone(),
                                after: after.clone(),
                            });
                        });
                    }
                }
                (Some(c), None) | (None, Some(c)) => result.push(PrefabChange::Component {
                    source_id,
                    component: schema.name.clone(),
                    fields: c.fields.clone(),
                    added: new.contains_key(&id),
                }),
                _ => unreachable!("组件来自两侧键的并集"),
            }
        }
    }
    Ok(result)
}
