//! 变体的覆盖始终相对直属基资产。只更新真正改过的字段，不能把继承来的值固化成整份资产。

use std::collections::{BTreeMap, BTreeSet};

use xgc_base::EntityId;
use xgc_reflect::{Component, ComponentId, FieldPath, Registry, Value};
use xgc_store::{
    decode_prefab, encode_prefab, PrefabDefinition, PrefabLayer, PrefabOp, ResolvedPrefab,
    StoreError,
};
use xgc_world::{
    AnimationLayers, AnimationState, GlobalTransform, Parent, PrefabFieldOverride, World, WorldData,
};

use super::ProjectPrefabs;

pub(super) fn definition(
    project: &ProjectPrefabs,
    resolved: &ResolvedPrefab,
    candidate: WorldData,
    registry: &Registry,
) -> Result<PrefabDefinition, String> {
    if resolved.variant_source.is_none() {
        return Ok(PrefabDefinition::Flat { world: candidate });
    }
    let PrefabDefinition::Variant {
        base,
        mut structure,
        overrides,
    } = decode_prefab(&resolved.layers[0].bytes).map_err(|err| err.to_string())?
    else {
        return Err("变体缺少定义".into());
    };
    structural_diff(&resolved.world, &candidate, &mut structure)?;
    // 不从磁盘重新读父层，两个反证都使用预览的同一份依赖原文。
    let resolve = |definition: &PrefabDefinition| -> Result<WorldData, String> {
        let bytes = encode_prefab(definition).map_err(|e| e.to_string())?;
        let target = &resolved.layers[0].path;
        project
            .resolve(target, registry, |path| {
                if path == target {
                    return Ok(bytes.clone());
                }
                resolved.layers[1..]
                    .iter()
                    .find(|layer| layer.path == path)
                    .map(|layer| layer.bytes.clone())
                    .ok_or_else(|| StoreError::Format("变体的基资产路径已变化".into()))
            })
            .map(|p| p.world)
            .map_err(|e| e.to_string())
    };
    let mut definition = PrefabDefinition::Variant {
        base,
        structure,
        overrides: vec![],
    };
    let parent_fields = fields(&resolve(&definition)?, registry)?;
    let current = fields(&resolved.world, registry)?;
    let desired = fields(&candidate, registry)?;
    let mut changed = BTreeSet::new();
    let mut projected = Vec::new();
    for (address, value) in &desired {
        if current.get(address) == Some(value) {
            continue;
        }
        changed.insert(address.clone());
        let (entity, component, name) = address;
        let before = parent_fields.get(address).ok_or("结构增量缺少字段")?;
        if let Some(changes) =
            PrefabFieldOverride::table_changes(*entity, *component, name, before, value)?
        {
            projected.extend(changes);
            continue;
        }
        let graph = (*component == AnimationState::ID && name == "machine")
            || (*component == AnimationLayers::ID && name == "layers");
        visit(name, before, value, graph, &mut |path, _, value| {
            projected.push(PrefabFieldOverride {
                source_id: *entity,
                component: *component,
                field_path: path,
                value: value.clone(),
            })
        });
    }
    for entry in overrides {
        let key = (
            entry.source_id,
            entry.component,
            FieldPath::parse(&entry.field_path)?.root().to_owned(),
        );
        if desired.contains_key(&key) && !changed.contains(&key) {
            projected.push(entry)
        }
    }
    projected.sort_by(|a, b| {
        (a.source_id, a.component, &a.field_path).cmp(&(b.source_id, b.component, &b.field_path))
    });
    if let PrefabDefinition::Variant { overrides, .. } = &mut definition {
        *overrides = projected
    }
    if fields(&resolve(&definition)?, registry)? != desired {
        return Err("变体覆盖不能还原实例字段".into());
    }
    Ok(definition)
}

// 保持既有挂载与源 ID，新增行先于重挂，最后才删除已经脱离的行。
fn structural_diff(
    before: &WorldData,
    after: &WorldData,
    ops: &mut Vec<PrefabOp>,
) -> Result<(), String> {
    let existing: BTreeMap<_, _> = before.entities.iter().map(|e| (e.id, e)).collect();
    let mut remaining = BTreeSet::new();
    for row in &after.entities {
        remaining.insert(row.id);
        if !existing.contains_key(&row.id) {
            ops.push(PrefabOp::Add {
                entity: row.clone(),
            })
        }
    }
    for row in &after.entities {
        let source_id = row.id;
        let Some(old) = existing.get(&source_id) else {
            continue;
        };
        for c in &old.components {
            if !row.components.iter().any(|v| v.component == c.component) {
                ops.push(PrefabOp::RemoveComponent {
                    source_id,
                    component: c.component,
                });
            }
        }
        for c in &row.components {
            let previous = old.components.iter().find(|v| v.component == c.component);
            if previous.is_none() {
                ops.push(PrefabOp::AddComponent {
                    source_id,
                    component: c.clone(),
                });
            } else if c.component == Parent::ID && previous != Some(c) {
                let Some((_, Value::Entity(parent))) = c.fields.iter().find(|(k, _)| k == "entity")
                else {
                    return Err("父源缺失".into());
                };
                ops.push(PrefabOp::Reparent {
                    source_id,
                    parent: EntityId::from_raw(*parent),
                });
            }
        }
    }
    ops.extend(
        existing
            .keys()
            .filter(|id| !remaining.contains(id))
            .map(|&source_id| PrefabOp::Remove { source_id }),
    );
    Ok(())
}

type Fields = BTreeMap<(EntityId, ComponentId, String), Value>;

fn fields(data: &WorldData, registry: &Registry) -> Result<Fields, String> {
    let mut world = World::with_project_registry(registry).map_err(|err| err.to_string())?;
    world.restore_world_data(data)?;
    let mut values = BTreeMap::new();
    for row in world.world_data().entities {
        for component in row.components {
            if component.component != GlobalTransform::ID {
                for (name, value) in component.fields {
                    values.insert((row.id, component.component, name), value);
                }
            }
        }
    }
    Ok(values)
}

// 相同形状的容器逐叶记录；增删槽位或切换枚举分支时才替换该容器。
pub(super) fn diff(
    name: &str,
    from: &Value,
    to: &Value,
    emit: &mut impl FnMut(String, &Value, &Value),
) {
    visit(name, from, to, false, emit);
}

fn visit(
    name: &str,
    from: &Value,
    to: &Value,
    graph: bool,
    emit: &mut impl FnMut(String, &Value, &Value),
) {
    if from == to {
        return;
    }
    match (from, to) {
        (Value::List(a), Value::List(b)) if a.len() == b.len() => {
            if graph {
                let Some(keys) = PrefabFieldOverride::graph_list_keys(name, a, b) else {
                    emit(name.to_owned(), from, to);
                    return;
                };
                for ((old, new), key) in a.iter().zip(b).zip(keys) {
                    let segment = FieldPath::key_segment(&key);
                    visit(&format!("{name}{segment}"), old, new, graph, emit);
                }
            } else {
                for (i, (old, new)) in a.iter().zip(b).enumerate() {
                    diff(&format!("{name}[{i}]"), old, new, emit);
                }
            }
        }
        (Value::Map(a), Value::Map(b)) | (Value::Struct(a), Value::Struct(b))
            if a.keys().eq(b.keys()) =>
        {
            for (key, value) in b {
                let part = if matches!(to, Value::Map(_)) {
                    FieldPath::key_segment(key)
                } else {
                    format!(".{key}")
                };
                visit(&format!("{name}{part}"), &a[key], value, graph, emit);
            }
        }
        (
            Value::Enum {
                variant: a,
                payload: old,
            },
            Value::Enum {
                variant: b,
                payload: new,
            },
        ) if a == b => {
            visit(&format!("{name}.{a}"), old, new, graph, emit);
        }
        _ => emit(name.to_owned(), from, to),
    }
}

pub(super) fn check_layers(
    project: &ProjectPrefabs,
    target: &std::path::Path,
    bytes: &[u8],
    layers: &[PrefabLayer],
    registry: &Registry,
) -> Result<(), String> {
    if layers.is_empty() {
        return Ok(());
    }
    let current = project
        .resolve(target, registry, |path| {
            if path == target {
                Ok(bytes.to_vec())
            } else {
                std::fs::read(path).map_err(StoreError::Io)
            }
        })
        .map_err(|err| format!("变体基资产重新解析失败：{err}"))?;
    if !current
        .layers
        .iter()
        .skip(1)
        .map(|layer| (&layer.path, &layer.bytes))
        .eq(layers.iter().map(|layer| (&layer.path, &layer.bytes)))
    {
        return Err("变体基资产已被外部修改，请重新规划".into());
    }
    Ok(())
}
