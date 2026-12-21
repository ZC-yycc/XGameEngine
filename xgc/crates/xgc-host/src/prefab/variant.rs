//! 变体的覆盖始终相对直属基资产。只更新真正改过的字段，不能把继承来的值固化成整份资产。

use std::collections::{BTreeMap, BTreeSet};

use xgc_base::EntityId;
use xgc_reflect::{Component, ComponentId, FieldPath, Registry, Value};
use xgc_store::{decode_prefab, PrefabDefinition, PrefabLayer, ResolvedPrefab, StoreError};
use xgc_world::{apply_prefab_overrides, GlobalTransform, PrefabFieldOverride, World, WorldData};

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
    let PrefabDefinition::Variant { base, overrides } =
        decode_prefab(&resolved.layers[0].bytes).map_err(|err| err.to_string())?
    else {
        return Err("变体缺少定义".into());
    };
    // 使用同一次解析的原文。若基资产在预览之后有任何变化，提交时另行拒绝。
    let layers = &resolved.layers[1..];
    let parent = project
        .resolve(&layers[0].path, registry, |path| {
            layers
                .iter()
                .find(|layer| layer.path == path)
                .map(|layer| layer.bytes.clone())
                .ok_or_else(|| StoreError::Format("变体的基资产路径已变化".into()))
        })
        .map_err(|err| err.to_string())?;
    let parent_fields = fields(&parent.world, registry)?;
    let current = fields(&resolved.world, registry)?;
    let desired = fields(&candidate, registry)?;
    if current.keys().ne(desired.keys()) {
        return Err("变体字段 Apply 不能增删实体或组件".into());
    }
    let mut changed = BTreeSet::new();
    let mut projected = Vec::new();
    for (address, value) in &desired {
        if current[address] == *value {
            continue;
        }
        changed.insert(address.clone());
        let (entity, component, name) = address;
        let mut record = |path, value| {
            projected.push(PrefabFieldOverride {
                source_id: *entity,
                component: *component,
                field_path: path,
                value,
            })
        };
        diff(name, &parent_fields[address], value, &mut record);
    }
    if changed.is_empty() {
        return Ok(PrefabDefinition::Variant { base, overrides });
    }
    for entry in overrides {
        let root = FieldPath::parse(&entry.field_path)?.root().to_owned();
        if !changed.contains(&(entry.source_id, entry.component, root)) {
            projected.push(entry);
        }
    }
    projected.sort_by(|a, b| {
        (a.source_id, a.component, &a.field_path).cmp(&(b.source_id, b.component, &b.field_path))
    });
    // 用实际反射写路径和正式解析器做反证，避免发布只读字段或派生值导致的不可重建候选。
    let check = apply_prefab_overrides(&parent.world, &projected, registry)?;
    if fields(&check, registry)? != desired {
        return Err("变体覆盖不能还原实例字段".into());
    }
    Ok(PrefabDefinition::Variant {
        base,
        overrides: projected,
    })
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
fn diff(name: &str, from: &Value, to: &Value, emit: &mut impl FnMut(String, Value)) {
    if from == to {
        return;
    }
    match (from, to) {
        (Value::List(a), Value::List(b)) if a.len() == b.len() => {
            for (i, (old, new)) in a.iter().zip(b).enumerate() {
                diff(&format!("{name}[{i}]"), old, new, emit);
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
                diff(&format!("{name}{part}"), &a[key], value, emit);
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
            diff(&format!("{name}.{a}"), old, new, emit);
        }
        _ => emit(name.to_owned(), to.clone()),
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
