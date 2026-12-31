//! 可序列化的实体数据与组件工厂。
//!
//! `EntityData` 是命令 / Agent 协议里的稳定形态：组件 ID + 字段值。反序列化后
//! 由 [`ComponentFactory`] 构造真实组件列；这样 `Command` 可以序列化，而不需要
//! 把类型擦除列写进 JSON。

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use xgc_base::{EntityId, EntityKey};
use xgc_reflect::{Component, ComponentId, ComponentSchema, Value};

use super::f32_column::F32Column;
use super::{Archetype, Column, EntityMeta, EntitySnapshot, SceneEnvironment, World};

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
        // 常见固定布局只含少数字段。大对象仍用集合限制最坏复杂度。
        if self.fields.len() <= 12 {
            for (i, (name, _)) in self.fields.iter().enumerate() {
                if self.fields[..i].iter().any(|(other, _)| other == name) {
                    return Err(format!("字段重复：{}.{name}", self.component));
                }
            }
            return Ok(());
        }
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
/// 世界文件与接入环境之前逐字节相同。默认保存实体列表；播放器可用同一字段声明逐行消费。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldData<Entities = Vec<EntityData>> {
    pub revision: u64,
    pub next_id: u64,
    pub entities: Entities,
    #[serde(default, skip_serializing_if = "SceneEnvironment::is_default")]
    pub environment: SceneEnvironment,
}

// 只有完整文档能凭空创建。流式接收方必须由加载者指定。
impl Default for WorldData {
    fn default() -> Self {
        Self {
            revision: 0,
            next_id: 0,
            entities: Vec::new(),
            environment: SceneEnvironment::default(),
        }
    }
}

impl<E> WorldData<E> {
    pub fn with_entities<T>(self, entities: T) -> WorldData<T> {
        let Self {
            revision,
            next_id,
            environment,
            entities: _,
        } = self;
        WorldData {
            revision,
            next_id,
            environment,
            entities,
        }
    }
}

#[derive(Clone)]
pub(crate) enum ComponentFactory {
    Typed(TypedFactory),
    F32(Arc<ComponentSchema>),
}

#[derive(Clone)]
pub(crate) struct TypedFactory {
    make: fn() -> Box<dyn Column>,
    pub register: fn(&mut xgc_reflect::Registry) -> Result<(), xgc_reflect::RegistryError>,
    pub name: &'static str,
}

impl ComponentFactory {
    pub(super) fn empty_column(&self) -> Box<dyn Column> {
        match self {
            Self::Typed(factory) => (factory.make)(),
            Self::F32(schema) => Box::new(F32Column::empty(Arc::clone(schema))),
        }
    }
}

// 仅在本次导出内借列。并行写视图可以暂时移走列，作者字段也可能不参与哈希，
// 因此这里按实际可见的列和完整字段声明取布局。
struct ExportColumn<'a> {
    component: ComponentId,
    column: &'a dyn Column,
    names: Vec<&'a str>,
}

impl Archetype {
    fn export_columns(&self) -> Vec<ExportColumn<'_>> {
        let mut columns: Vec<_> = self
            .columns
            .iter()
            .map(|(&component, column)| ExportColumn {
                component,
                column: column.as_ref(),
                names: column.field_names(),
            })
            .collect();
        columns.sort_unstable_by_key(|c| c.component);
        columns
    }
}

fn export_row(meta: &EntityMeta, columns: &[ExportColumn<'_>]) -> EntityData {
    let components = columns
        .iter()
        .map(|c| {
            let mut fields = Vec::with_capacity(c.names.len());
            for &name in &c.names {
                if let Some(value) = c.column.get_field(meta.row as usize, name) {
                    fields.push((name.to_owned(), value));
                }
            }
            ComponentData {
                component: c.component,
                fields,
            }
        })
        .collect();
    EntityData {
        id: meta.id,
        revision: meta.revision,
        components,
    }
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
        self.factories.insert(
            T::ID,
            ComponentFactory::Typed(TypedFactory {
                make: || Box::new(Vec::<T>::new()),
                register: xgc_reflect::Registry::register::<T>,
                name: T::NAME,
            }),
        );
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
        let (_, meta) = self.meta_by_id(id)?;
        let arch = self.archetypes.get(meta.archetype as usize)?;
        Some(export_row(&meta, &arch.export_columns()))
    }

    /// 整个世界转成可序列化形态；实体按 `EntityId` 排序。
    pub fn world_data(&self) -> WorldData {
        let mut entities = Vec::with_capacity(self.len());
        for arch in self.archetypes.iter().filter(|a| !a.entities.is_empty()) {
            // 同布局只排序和读取一次字段声明，避免为每个实体复制单行组件列。
            let columns = arch.export_columns();
            for key in &arch.entities {
                entities.push(export_row(&self.metas[key.index() as usize], &columns));
            }
        }
        entities.sort_unstable_by_key(|entity| entity.id);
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
        self.restore_world_from(
            data.entities.len(),
            |push| {
                for entity in &data.entities {
                    push(entity)?;
                }
                Ok(WorldData {
                    revision: data.revision,
                    next_id: data.next_id,
                    environment: data.environment.clone(),
                    entities: (),
                })
            },
            before_replace,
        )
    }

    /// 文件读取方只需保留当前行。完整包络、尾部和所有字段验证完毕才提交，失败时旧句柄仍有效。
    pub fn restore_world_from(
        &mut self,
        capacity: usize,
        read: impl FnOnce(
            &mut dyn FnMut(&EntityData) -> Result<(), String>,
        ) -> Result<WorldData<()>, String>,
        before_replace: impl FnOnce(&World),
    ) -> Result<(), String> {
        // 暂存整列而非逐实体快照。旧世界在最后一行及挂载标记都通过前仍可供卸载回调读取。
        let mut layouts = self.archetype_index.clone();
        // 在提交之前只需按组件号找到正在写的列。连续同布局实体共用已排好的位置，
        // 不必为每个字段组再查一次原型和列的哈希表。
        let mut staged: Vec<_> = self.archetypes.iter().map(|_| None).collect();
        let mut previous = None;
        let mut rows = Vec::with_capacity(capacity);
        let mut ids = None;
        let mut components = Vec::new();
        let mut mounts = Vec::new();
        let mut failed = false;
        let data = read(&mut |entity| {
            // 一行可能只写完部分列。即使读取方忽略错误，也不能让列长不一致的世界生效。
            if failed {
                return Err("先前的实体写入失败".into());
            }
            failed = true;
            entity.id.validate().map_err(|error| error.to_string())?;
            // 保存器按 ID 递增写入。首次遇到乱序才回填前缀，仍在重复行当场报错。
            if ids.is_none() && rows.last().is_some_and(|(id, _, _)| *id >= entity.id) {
                let mut seen = HashSet::with_capacity(capacity.max(rows.len()));
                seen.extend(rows.iter().map(|&(id, _, _)| id));
                ids = Some(seen);
            }
            if ids.as_mut().is_some_and(|seen| !seen.insert(entity.id)) {
                return Err(format!("实体 ID 已被占用：{}", entity.id));
            }
            let index = if let Some(index) = previous.filter(|_| {
                entity
                    .components
                    .iter()
                    .map(|c| c.component)
                    .eq(components.iter().copied())
            }) {
                index
            } else {
                components.clear();
                components.extend(entity.components.iter().map(|c| c.component));
                components.sort_unstable_by_key(|id| id.0);
                if let Some(pair) = components.windows(2).find(|pair| pair[0] == pair[1]) {
                    return Err(format!("组件重复：{}", pair[0]));
                }
                let index = if let Some(&index) = layouts.get(&components) {
                    index
                } else {
                    let index = staged.len() as u32;
                    staged.push(None);
                    layouts.insert(components.clone(), index);
                    index
                };
                previous = Some(index);
                index
            };
            let columns =
                staged[index as usize].get_or_insert_with(|| Vec::with_capacity(components.len()));
            let first = columns.is_empty();
            for (pos, component) in entity.components.iter().enumerate() {
                component.validate_unique_fields()?;
                let id = component.component;
                // 首行按文件顺序建列以保留首错，之后允许同一组组件任意排列。
                if first {
                    columns.push((id, self.factory(id)?.empty_column()));
                }
                let slot = if columns[pos].0 == id {
                    pos
                } else {
                    components
                        .binary_search_by_key(&id.0, |c| c.0)
                        .expect("原型包含当前组件")
                };
                columns[slot].1.push_fields(&component.fields)?;
            }
            if first {
                columns.sort_unstable_by_key(|(id, _)| id.0);
            }
            if self.attachments.is_some() {
                // 仍按组件 ID 升序发号，与源文件中的排列无关。
                mounts.extend(
                    columns
                        .iter()
                        .filter(|(_, col)| col.f32_schema().is_some())
                        .map(|(id, _)| (entity.id, *id)),
                );
            }
            rows.push((entity.id, entity.revision, index));
            failed = false;
            Ok(())
        })?;
        if failed {
            return Err("实体写入失败，不能提交世界".into());
        }

        let attachments = self.fresh_attachments(mounts.into_iter())?;
        before_replace(self);
        self.instance = crate::WorldInstance::new();
        // 场景文档只含所属场景内的变换，切场不能继承上一关运行期的参考系。
        self.origin = crate::WorldCell::ZERO;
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
        self.environment = data.environment;
        self.archetype_index = layouts;
        for (index, columns) in staged.into_iter().enumerate() {
            if let Some(columns) = columns {
                let arch = Archetype {
                    entities: Vec::new(),
                    columns: super::columns::Columns::new(columns.into_iter().collect()),
                    hash_layout: Default::default(),
                };
                if index == self.archetypes.len() {
                    self.archetypes.push(arch);
                } else {
                    self.archetypes[index] = arch;
                }
            }
        }
        self.by_id.reserve(rows.len());
        self.metas
            .reserve(rows.len().saturating_sub(self.metas.len()));
        for (id, revision, archetype) in rows {
            let key = self.alloc_key();
            self.by_id.insert(id, key);
            let arch = &mut self.archetypes[archetype as usize];
            let meta = &mut self.metas[key.index() as usize];
            meta.id = id;
            meta.revision = revision;
            meta.archetype = archetype;
            meta.row = arch.entities.len() as u32;
            arch.entities.push(key);
            self.next_id = self.next_id.max(id.raw() + 1);
            if arch.columns.contains_key(&super::Script::ID) {
                self.script_epoch = self.script_epoch.wrapping_add(1);
            }
            self.bump_hierarchy_epoch();
            self.invalidate_transform_cache();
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
            let mut column = self.factory(component.component)?.empty_column();
            column.push_fields(&component.fields)?;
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
