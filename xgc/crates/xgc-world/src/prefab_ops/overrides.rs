//! 在结构增量执行后的有效实体上应用字段，避免把父链和来源当作一般字段修改。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use xgc_base::EntityId;
use xgc_reflect::{ComponentId, FieldPath, FieldSchema, Registry, Value};

use super::{apply::asset_parents, rebuild_globals};
use crate::{
    AnimationLayers, AnimationState, Animator, Component, GlobalTransform, Parent, PrefabInstance,
    Script, World, WorldData,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabFieldOverride {
    pub source_id: EntityId,
    pub component: ComponentId,
    pub field_path: String,
    pub value: Value,
}

/// 在直属基资产上校验并投影一层覆盖，保留它的源 ID、修订号和游标。
pub fn apply_prefab_overrides(
    base: &WorldData,
    overrides: &[PrefabFieldOverride],
    registry: &Registry,
) -> Result<WorldData, String> {
    let mut world = World::with_project_registry(registry).map_err(|error| error.to_string())?;
    let root = base
        .entities
        .iter()
        .find(|row| {
            !row.components
                .iter()
                .any(|component| component.component == Parent::ID)
        })
        .ok_or("预制体基资产没有根实体")?;
    asset_parents(&world, base, root.id)?;
    world.restore_world_data(base)?;
    let mut entries = overrides
        .iter()
        .map(|entry| {
            let path = FieldPath::parse(&entry.field_path)?;
            let mapped = match (entry.component, path.root()) {
                (Animator::ID, "events") if !path.is_root() => {
                    Some(super::events::resolve(&world, entry.source_id, &path))
                }
                (AnimationState::ID, "machine") | (AnimationLayers::ID, "layers")
                    if !path.is_root() =>
                {
                    Some(
                        super::graph::bindings::resolve(&world, entry.source_id, &path)
                            .map_err(|e| format!("动画图定位失败：{e}")),
                    )
                }
                _ => None,
            };
            let (target, address) = if let Some(result) = mapped {
                let address = result.map_err(|e| {
                    format!(
                        "变体 #{} 的 {} 无效：{e}",
                        entry.source_id, entry.field_path
                    )
                })?;
                (
                    FieldPath::parse(&address)?,
                    std::borrow::Cow::Owned(address),
                )
            } else {
                (path, std::borrow::Cow::Borrowed(entry.field_path.as_str()))
            };
            Ok(((entry.source_id, entry.component, target), (entry, address)))
        })
        .collect::<Result<Vec<_>, String>>()?;
    entries.sort_by(|(left, _), (right, _)| left.cmp(right));
    for pair in entries.windows(2) {
        let ((entity, component, path), _) = &pair[0];
        let ((other, other_component, other_path), (entry, _)) = &pair[1];
        if entity == other && component == other_component && path.is_prefix_of(other_path) {
            return Err(format!(
                "预制体变体的覆盖地址重复或重叠：{entity}.{component}.{}",
                entry.field_path
            ));
        }
    }

    let mut result = base.clone();
    let indexes: BTreeMap<_, _> = base
        .entities
        .iter()
        .enumerate()
        .map(|(index, row)| (row.id, index))
        .collect();
    for ((entity, component, path), (entry, address)) in entries {
        let invalid = |error| {
            format!(
                "预制体变体的覆盖 {entity}.{component}.{} 无效：{error}",
                entry.field_path
            )
        };
        let target = writable_prefab_field(registry, component, &path).map_err(invalid)?;
        if !target.fits(&entry.value) {
            return Err(invalid(format!(
                "期望 {}，实际 {}",
                target.ty,
                entry.value.kind()
            )));
        }
        // 真实组件处理缺省值和字段转换。只投影改过的根字段，无关字段保留原样。
        world
            .set_field_raw(entity, component, &address, &entry.value)
            .map_err(invalid)?;
        let value = world
            .get_field(entity, component, path.root())
            .ok_or_else(|| invalid("写入后无法读取字段".into()))?;
        let data = result.entities[indexes[&entity]]
            .components
            .iter_mut()
            .find(|data| data.component == component)
            .expect("已在同一实体的真实组件校验");
        if let Some((_, slot)) = data.fields.iter_mut().find(|(name, _)| name == path.root()) {
            *slot = value;
        } else {
            data.fields.push((path.root().to_string(), value));
        }
    }
    // 即使没有字段覆盖，结构增量也可能改变父链。
    rebuild_globals(&mut result.entities, None, &[], None)?;
    if let Some(problem) = World::validate_data(&result, registry).into_iter().next() {
        return Err(format!("预制体变体的有效数据无效：{}", problem.message));
    }
    Ok(result)
}

pub(super) fn writable_prefab_field<'a>(
    registry: &'a Registry,
    component: ComponentId,
    path: &FieldPath,
) -> Result<&'a FieldSchema, String> {
    let schema = registry.get(component).ok_or("组件未注册")?;
    let root = schema
        .fields
        .iter()
        .find(|field| field.name == path.root())
        .ok_or("根字段不存在")?;
    if changes_structure(component, path.root()) {
        return Err("不能覆盖实体结构、来源或组件关联键".into());
    }
    path.writable_schema(root)
}

fn changes_structure(component: ComponentId, field: &str) -> bool {
    matches!(
        component,
        Parent::ID | PrefabInstance::ID | GlobalTransform::ID
    ) || (component == Script::ID && field == "paths")
}
