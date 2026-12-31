//! 按实例来源逐成员还原同一个作者字段，派生变换随同一笔事务刷新。

use std::collections::{BTreeMap, BTreeSet};

use xgc_base::EntityId;
use xgc_reflect::{ComponentId, FieldPath, Registry, Value};

use super::{find_root, instance_entities, overrides::writable_prefab_field, read_component};
use crate::{Command, Component, EntityData, Parent, Plan, PrefabInstance, World, WorldData};

struct SourceMember<'a> {
    row: &'a EntityData,
    current: BTreeMap<EntityId, EntityId>,
    sources: BTreeMap<EntityId, &'a EntityData>,
}

impl World {
    /// 从来源实体读同一路径，只为有实际变化的字段生成 SetField。
    pub fn plan_prefab_field_revert(
        &self,
        prefab: &WorldData,
        entity: EntityId,
        component: ComponentId,
        field: &str,
        registry: &Registry,
    ) -> Result<Plan, String> {
        self.plan_prefab_field_reverts(&[(entity, prefab)], component, field, registry)
    }

    /// 每个成员按自己的来源和引用映射取值，父子同时还原时只传播一次。
    pub fn plan_prefab_field_reverts(
        &self,
        targets: &[(EntityId, &WorldData)],
        component: ComponentId,
        field: &str,
        registry: &Registry,
    ) -> Result<Plan, String> {
        let path = FieldPath::parse(field)?;
        let target = writable_prefab_field(registry, component, &path)?;
        let mut seen = BTreeSet::new();
        let mut edits = Vec::new();
        for &(entity, prefab) in targets {
            if !seen.insert(entity) {
                return Err(format!("重复选择实例成员 {entity}"));
            }
            if let Some(value) =
                self.prefab_field_change(prefab, entity, component, field, &path, target)?
            {
                edits.push((entity, value));
            }
        }
        let mut commands = Vec::new();
        if component == crate::Transform::ID && !edits.is_empty() {
            commands = self.plan_local_transform_field(field, &edits)?;
        } else {
            for (entity, value) in edits {
                let command = Command::SetField {
                    entity,
                    component,
                    field: field.to_owned(),
                    value,
                };
                let switch = command.material_switch();
                commands.push(command);
                // 单字段还原不等同于主动输入材质数值，不能连带启用另一个覆盖字段。
                if let Some((_, flag)) = switch {
                    if self.get_field(entity, component, flag) == Some(Value::Bool(false)) {
                        commands.push(Command::SetField {
                            entity,
                            component,
                            field: flag.into(),
                            value: Value::Bool(false),
                        });
                    }
                }
            }
        }
        let plan = self.plan(commands);
        if !plan.is_valid() {
            return Err(format!("字段 Revert 计划无效：{:?}", plan.diagnostics));
        }
        Ok(plan)
    }

    fn source_member<'a>(
        &self,
        prefab: &'a WorldData,
        entity: EntityId,
    ) -> Result<SourceMember<'a>, String> {
        let (root, instance) = find_root(self, entity)?;
        if instance.source.is_empty() {
            return Err("预制体实例没有来源资产".into());
        }
        let current = instance_entities(self, root, instance)?;
        let source_id = EntityId::from_raw(
            self.get::<PrefabInstance>(self.key(entity).expect("已定位实例成员"))
                .expect("已核对成员来源")
                .source_id,
        );

        let mut sources = BTreeMap::new();
        for source in &prefab.entities {
            source.id.validate().map_err(|err| err.to_string())?;
            if sources.insert(source.id, source).is_some() {
                return Err(format!("预制体来源实体 ID 重复：{}", source.id));
            }
            if source
                .components
                .iter()
                .any(|item| item.component == PrefabInstance::ID)
            {
                return Err("预制体资产不能包含实例来源标记".into());
            }
        }
        let source = sources
            .get(&source_id)
            .copied()
            .ok_or_else(|| format!("预制体缺少来源实体：{source_id}"))?;
        let root_source = EntityId::from_raw(instance.source_id);
        check_source_root(&sources, source_id, root_source)?;

        Ok(SourceMember {
            row: source,
            current,
            sources,
        })
    }

    /// 脚本列表是结构数据。此处仅读取对应成员的完整顺序，不放宽变体覆盖和普通字段还原的限制。
    pub fn prefab_script_paths(
        &self,
        prefab: &WorldData,
        entity: EntityId,
    ) -> Result<Vec<String>, String> {
        let member = self.source_member(prefab, entity)?;
        let row = member
            .row
            .components
            .iter()
            .find(|c| c.component == crate::Script::ID)
            .ok_or_else(|| format!("来源实体 {} 没有脚本", member.row.id))?;
        Ok(read_component::<crate::Script>(row)?.paths)
    }

    fn prefab_field_change(
        &self,
        prefab: &WorldData,
        entity: EntityId,
        component: ComponentId,
        field: &str,
        path: &FieldPath,
        target: &xgc_reflect::FieldSchema,
    ) -> Result<Option<Value>, String> {
        let SourceMember {
            row: source,
            current,
            sources,
        } = self.source_member(prefab, entity)?;
        let source_id = source.id;
        // 用真实组件工厂补齐磁盘省略的字段，随后在两边用同一个 FieldPath 寻址。
        let source_root = self
            .snapshot_from_data(source)?
            .get(component, path.root())
            .ok_or_else(|| format!("预制体来源 {source_id} 缺少组件 {component} 的字段 {field}"))?;
        let local_root = self
            .get_field(entity, component, path.root())
            .ok_or_else(|| format!("实例实体 {entity} 缺少组件 {component} 的字段 {field}"))?;
        let mut value = path
            .read(&source_root)
            .map_err(|err| format!("预制体来源 {source_id} 的字段 {field}：{err}"))?
            .clone();
        let before = path
            .read(&local_root)
            .map_err(|err| format!("实例实体 {entity} 的字段 {field}：{err}"))?;
        if !target.fits(&value) {
            return Err(format!(
                "字段 {field} 期望 {}，来源为 {}",
                target.ty,
                value.kind()
            ));
        }
        remap_references(&mut value, &|id| {
            // 资产 ID 与实例 ID 各在自己的空间。缺成员时拒绝，避免碰巧命中场景里的同号实体。
            sources
                .get(&id)
                .and_then(|_| current.get(&id).copied())
                .ok_or_else(|| format!("字段引用的来源实体 {id} 在当前实例中无法对位"))
        })?;
        Ok((before != &value).then_some(value))
    }
}

// 允许平铺资产有多个根，但所选来源必须属于该实例对应的根。
fn check_source_root(
    sources: &BTreeMap<EntityId, &EntityData>,
    mut id: EntityId,
    root: EntityId,
) -> Result<(), String> {
    let mut visited = BTreeSet::new();
    while let Some(row) = sources.get(&id) {
        if !visited.insert(id) {
            return Err(format!("预制体来源父链存在循环：{id}"));
        }
        let mut parents = row
            .components
            .iter()
            .filter(|data| data.component == Parent::ID);
        let Some(parent) = parents.next() else {
            if id == root {
                return Ok(());
            }
            break;
        };
        if parents.next().is_some() {
            return Err(format!("预制体来源实体 {id} 的 Parent 组件重复"));
        }
        id = read_component::<Parent>(parent)?.entity;
    }
    Err(format!("预制体来源与实例根 {root} 不匹配"))
}

pub(super) fn remap_references(
    value: &mut Value,
    map: &impl Fn(EntityId) -> Result<EntityId, String>,
) -> Result<(), String> {
    match value {
        Value::Entity(raw) => {
            let source = EntityId::from_raw(*raw);
            *raw = map(source)?.raw();
        }
        Value::List(values) => {
            for value in values {
                remap_references(value, map)?;
            }
        }
        Value::Struct(values) | Value::Map(values) => {
            for value in values.values_mut() {
                remap_references(value, map)?;
            }
        }
        Value::Enum { payload, .. } => remap_references(payload, map)?,
        _ => {}
    }
    Ok(())
}
