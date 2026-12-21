//! 可序列化的实体数据与组件工厂。
//!
//! `EntityData` 是命令 / Agent 协议里的稳定形态：组件 ID + 字段值。反序列化后
//! 由 [`ComponentFactory`] 构造真实组件列；这样 `Command` 可以序列化，而不需要
//! 把类型擦除列写进 JSON。

use std::any::Any;
use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use xgc_base::{EntityId, EntityKey};
use xgc_reflect::{Component, ComponentId, ComponentSchema, Value};

use super::f32_column::F32Column;
use super::{Column, EntitySnapshot, SceneEnvironment, World};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntityData {
    pub id: EntityId,
    pub revision: u64,
    pub components: Vec<ComponentData>,
}

impl EntityData {
    pub fn new(id: EntityId) -> Self {
        Self {
            id,
            revision: 0,
            components: Vec::new(),
        }
    }

    pub fn with_id(mut self, id: EntityId) -> Self {
        self.id = id;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComponentData {
    pub component: ComponentId,
    pub fields: Vec<(String, Value)>,
}

impl ComponentData {
    /// 用组件自己的反射声明构造持久化 / 命令数据。
    pub fn from_component<T: Component>(component: &T) -> Self {
        let fields = T::fields()
            .into_iter()
            .map(|field| {
                let name = field.name;
                let value = component
                    .get_field(name)
                    .unwrap_or_else(|| panic!("{} 未提供已声明的字段 {name}", T::NAME));
                (name.to_owned(), value)
            })
            .collect();
        Self {
            component: T::ID,
            fields,
        }
    }

    fn validate_unique_fields(&self) -> Result<(), String> {
        let mut names = HashSet::new();
        for (name, _) in &self.fields {
            if !names.insert(name.as_str()) {
                return Err(format!("字段重复：{}.{name}", self.component));
            }
        }
        Ok(())
    }
}

/// 可序列化的整个世界：实体按 `EntityId` 排序，便于逐字节比较。
///
/// `environment` 是场景级环境（光 / 环境光）；缺省环境不落盘，因此没有光源的
/// 世界文件与接入环境之前逐字节相同。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorldData {
    pub revision: u64,
    pub next_id: u64,
    pub entities: Vec<EntityData>,
    #[serde(default, skip_serializing_if = "SceneEnvironment::is_default")]
    pub environment: SceneEnvironment,
}

type CreateFn = fn(&[(String, Value)]) -> Result<Box<dyn Any>, String>;
type EmptyColumnFn = fn() -> Box<dyn Column>;
type PushAnyFn = fn(&mut Box<dyn Column>, Box<dyn Any>) -> Result<(), String>;

#[derive(Clone)]
pub(crate) enum ComponentFactory {
    Typed(TypedFactory),
    F32(Arc<ComponentSchema>),
}

#[derive(Clone)]
pub(crate) struct TypedFactory {
    create: CreateFn,
    empty_column: EmptyColumnFn,
    push_any: PushAnyFn,
}

impl TypedFactory {
    fn new<T: Component>() -> Self {
        Self {
            create: create_component::<T>,
            empty_column: empty_column::<T>,
            push_any: push_component::<T>,
        }
    }

    fn create(&self, fields: &[(String, Value)]) -> Result<Box<dyn Any>, String> {
        (self.create)(fields)
    }

    fn empty_column(&self) -> Box<dyn Column> {
        (self.empty_column)()
    }

    fn push_any(&self, column: &mut Box<dyn Column>, value: Box<dyn Any>) -> Result<(), String> {
        (self.push_any)(column, value)
    }
}

fn create_component<T: Component>(fields: &[(String, Value)]) -> Result<Box<dyn Any>, String> {
    let mut value = T::default_value();
    for (field, field_value) in fields {
        value
            .set_field(field, field_value)
            .map_err(|message| format!("{}: {message}", T::NAME))?;
    }
    Ok(Box::new(value))
}

fn empty_column<T: Component>() -> Box<dyn Column> {
    Box::new(Vec::<T>::new())
}

fn push_component<T: Component>(
    column: &mut Box<dyn Column>,
    value: Box<dyn Any>,
) -> Result<(), String> {
    let value = value
        .downcast::<T>()
        .map_err(|_| format!("{} 组件类型不匹配", T::NAME))?;
    let values = column
        .as_any_mut()
        .downcast_mut::<Vec<T>>()
        .ok_or_else(|| format!("{} 列类型不匹配", T::NAME))?;
    values.push(*value);
    Ok(())
}

impl World {
    pub fn register_component<T: Component>(&mut self) {
        if self.attachments.is_some() {
            assert!(
                !self.factories.values().any(|factory| {
                    matches!(factory, ComponentFactory::F32(schema)
                    if schema.id == T::ID.0 || schema.name == T::NAME)
                }),
                "不能覆盖项目组件 {}",
                T::NAME
            );
        }
        self.factories
            .insert(T::ID, ComponentFactory::Typed(TypedFactory::new::<T>()));
    }

    /// 只读遍历存活实体及其当前句柄，顺序随运行时槽位变化。
    pub fn entity_keys(&self) -> impl Iterator<Item = (EntityId, EntityKey)> + '_ {
        self.metas
            .iter()
            .enumerate()
            .filter(|(_, meta)| meta.alive)
            .map(|(index, meta)| (meta.id, EntityKey::new(index as u32, meta.generation)))
    }

    /// 查看下一个未预留的分配游标。原值为 `u64::MAX` 表示已经耗尽。
    pub fn next_entity_id(&self) -> EntityId {
        EntityId::from_raw(self.next_id)
    }

    /// 把实体转成可序列化的稳定形态。
    pub fn entity_data(&self, id: EntityId) -> Option<EntityData> {
        let snapshot = self.capture_entity(id)?;
        let mut components = Vec::with_capacity(snapshot.component_ids().len());
        for component in snapshot.component_ids() {
            let fields = snapshot.fields(component)?;
            components.push(ComponentData { component, fields });
        }
        Some(EntityData {
            id,
            revision: snapshot.revision(),
            components,
        })
    }

    /// 整个世界转成可序列化形态；实体按 `EntityId` 排序。
    pub fn world_data(&self) -> WorldData {
        let mut entities: Vec<_> = self
            .metas
            .iter()
            .filter(|meta| meta.alive)
            .filter_map(|meta| self.entity_data(meta.id))
            .collect();
        entities.sort_by_key(|entity| entity.id.raw());
        WorldData {
            revision: self.revision,
            next_id: self.next_id,
            entities,
            environment: self.environment.clone(),
        }
    }

    /// 从可序列化世界数据重建；实体 ID / revision / 组件全部保留。
    pub fn restore_world_data(&mut self, data: &WorldData) -> Result<(), String> {
        self.restore_world_data_with(data, |_| {})
    }

    /// 全部实体都能构造后，才允许宿主对旧世界派发卸载钩子。
    pub fn restore_world_data_with(
        &mut self,
        data: &WorldData,
        before_replace: impl FnOnce(&World),
    ) -> Result<(), String> {
        let mut ids = HashSet::with_capacity(data.entities.len());
        let mut snapshots = Vec::with_capacity(data.entities.len());
        for entity in &data.entities {
            if !ids.insert(entity.id) {
                return Err(format!("实体 ID 已被占用：{}", entity.id));
            }
            snapshots.push(self.snapshot_from_data(entity)?);
        }

        let attachments = self.refreshed_f32_attachments(&snapshots)?;
        before_replace(self);
        self.host_ui_input = None;
        self.clear_raycast_handle();
        self.clear_body_motion_handle();
        self.body_restores.clear();
        self.physics_sleeping.clear();
        self.clear_collision_events();
        self.clear_animation_events();
        self.body_velocities.clear();
        self.physics_inputs.clear();
        self.character_moves.clear();
        self.physics_gravity = crate::DEFAULT_GRAVITY;
        for index in (0..self.metas.len()).rev() {
            let meta = self.metas[index];
            if meta.alive {
                let _ = self.despawn_raw(EntityKey::new(index as u32, meta.generation));
            }
        }
        // 运行句柄沿用槽位代际，按槽位回收则不会受实体索引的哈希顺序影响。
        self.free.sort_unstable_by(|a, b| b.cmp(a));
        self.revision = data.revision;
        self.next_id = data.next_id;
        self.environment = data.environment.clone();
        for snapshot in snapshots {
            self.restore_validated_entity_raw(snapshot);
        }
        self.attachments = attachments;
        Ok(())
    }

    fn factory(&self, component: ComponentId) -> Result<&ComponentFactory, String> {
        self.factories
            .get(&component)
            .ok_or_else(|| format!("组件未注册：{component}"))
    }

    /// 验证来自预制体的项目组件，不改动按实例规则重写的内建字段。
    pub(super) fn validate_prefab_project_components(
        &self,
        data: &EntityData,
    ) -> Result<(), String> {
        let mut seen = HashSet::new();
        for component in &data.components {
            if let ComponentFactory::F32(schema) = self.factory(component.component)? {
                if !seen.insert(component.component) {
                    return Err(format!("组件重复：{}", component.component));
                }
                component.validate_unique_fields()?;
                F32Column::new_row(Arc::clone(schema), &component.fields)?;
            }
        }
        Ok(())
    }

    /// 把可序列化数据构造成一列一行的实体快照；校验实体 ID 和组件数据。
    pub fn snapshot_from_data(&self, data: &EntityData) -> Result<EntitySnapshot, String> {
        data.id.validate().map_err(|error| error.to_string())?;
        let mut components = Vec::with_capacity(data.components.len());
        let mut seen = HashSet::new();

        for component in &data.components {
            if !seen.insert(component.component) {
                return Err(format!("组件重复：{}", component.component));
            }
            component.validate_unique_fields()?;
            let column = match self.factory(component.component)? {
                ComponentFactory::Typed(factory) => {
                    let value = factory.create(&component.fields)?;
                    let mut column = factory.empty_column();
                    factory.push_any(&mut column, value)?;
                    column
                }
                ComponentFactory::F32(schema) => {
                    Box::new(F32Column::new_row(Arc::clone(schema), &component.fields)?)
                }
            };
            components.push((component.component, column));
        }

        components.sort_by_key(|(component, _)| component.0);
        Ok(EntitySnapshot::from_parts(
            data.id,
            data.revision,
            components,
        ))
    }
}
