//! 世界字段读写共用一条路径。组件只负责根字段与其 Rust 值的投影。

use xgc_base::EntityId;
use xgc_reflect::Component;
use xgc_reflect::{ComponentId, FieldPath, Value};

use crate::{Column, Command, Parent, PhysicsBody, Transform, World};

/// 批量 vec3 写入的无表数值模式。宿主按行求值，保持与 Lua 数值写入相同的
/// `f64 -> f32` 转换和成员顺序，同时避免为每个实体构造 Lua 数组。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BatchVec3Axis {
    Constant(f64),
    Linear { start: f64, step: f64 },
    Modulo { base: f64, step: f64, period: usize },
}

impl BatchVec3Axis {
    pub fn value(self, row: usize) -> f64 {
        match self {
            Self::Constant(value) => value,
            Self::Linear { start, step } => start + step * row as f64,
            Self::Modulo { base, step, period } => base + step * (row % period.max(1)) as f64,
        }
    }
}

/// 三列 vec3 的批量数值表达式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatchVec3Formula {
    pub axes: [BatchVec3Axis; 3],
}

impl BatchVec3Formula {
    pub fn value(self, row: usize) -> [f64; 3] {
        [
            self.axes[0].value(row),
            self.axes[1].value(row),
            self.axes[2].value(row),
        ]
    }
}

pub(crate) enum FieldEditError {
    Path(String),
    Value(String),
}

impl FieldEditError {
    pub(crate) fn message(self) -> String {
        match self {
            Self::Path(message) | Self::Value(message) => message,
        }
    }
}

pub(crate) fn is_nested(field: &str) -> bool {
    field.contains(['.', '[', ']'])
}

impl dyn Column {
    pub(crate) fn read_field(&self, row: usize, field: &str) -> Option<Value> {
        if !is_nested(field) {
            return self.get_field(row, field);
        }
        let path = FieldPath::parse(field).ok()?;
        let value = self.get_field(row, path.root())?;
        path.read(&value).ok().cloned()
    }

    pub(crate) fn write_field(
        &mut self,
        row: usize,
        field: &str,
        value: &Value,
    ) -> Result<Value, FieldEditError> {
        if !is_nested(field) {
            let before = self
                .get_field(row, field)
                .ok_or_else(|| FieldEditError::Path(format!("没有字段 {field}")))?;
            self.set_field(row, field, value)
                .map_err(FieldEditError::Value)?;
            return Ok(before);
        }
        let path = FieldPath::parse(field).map_err(FieldEditError::Path)?;
        let mut root = self
            .get_field(row, path.root())
            .ok_or_else(|| FieldEditError::Path(format!("没有字段 {}", path.root())))?;
        let before = path
            .replace(&mut root, value.clone())
            .map_err(FieldEditError::Path)?;
        self.set_field(row, path.root(), &root)
            .map_err(FieldEditError::Value)?;
        Ok(before)
    }
}

impl World {
    /// 批脚本常见的 vec3 根字段直接写入列。数值已经按成员顺序展开，
    /// 因此这里不再构造 10k 条命令和字段名副本，但仍保持一次 revision 与同一套校验。
    pub fn try_apply_batch_vec3(
        &mut self,
        entities: &[EntityId],
        component: ComponentId,
        field: &str,
        values: &[[f64; 3]],
    ) -> Result<bool, String> {
        if entities.len() != values.len() || is_nested(field) || self.attachments.is_some() {
            return Ok(false);
        }
        if component == Transform::ID && field == "position" {
            self.batch_meta_scratch.clear();
            if self.batch_meta_scratch.capacity() < entities.len() {
                self.batch_meta_scratch
                    .reserve(entities.len() - self.batch_meta_scratch.capacity());
            }
            for entity in entities {
                let key = self
                    .key(*entity)
                    .ok_or_else(|| format!("实体不存在：{entity}"))?;
                let meta = self
                    .meta(key)
                    .ok_or_else(|| format!("实体不存在：{entity}"))?;
                if !self.archetypes[meta.archetype as usize]
                    .columns
                    .contains_key(&component)
                {
                    return Err(format!("实体 {entity} 没有组件 {component}"));
                }
                self.batch_meta_scratch.push((key, meta));
            }
            self.invalidate_transform_cache();
            self.physics_sleeping.clear();
            let revision = self.bump_revision();
            let archetype = self
                .batch_meta_scratch
                .first()
                .map(|(_, meta)| meta.archetype);
            let homogeneous = archetype.is_some_and(|archetype| {
                self.batch_meta_scratch
                    .iter()
                    .all(|(_, meta)| meta.archetype == archetype)
            });
            if let Some(archetype) = archetype.filter(|_| homogeneous) {
                // 静态批脚本通常命中同一 archetype。把列借用提升到整批，避免每行重复
                // 查 HashMap、做 trait downcast 和建立临时列借用。元数据位于不同字段，
                // 可以与列同时借用，脏键仍按实体输入顺序登记。
                let column = self.archetypes[archetype as usize]
                    .columns
                    .get_mut(&component)
                    .expect("已校验批字段组件");
                let transforms = column
                    .as_any_mut()
                    .downcast_mut::<Vec<Transform>>()
                    .expect("内建 Transform 列类型不匹配");
                let metas = &mut self.metas;
                let dirty_keys = &mut self.transform_dirty_keys;
                for ((key, meta), value) in self.batch_meta_scratch.iter().zip(values) {
                    transforms[meta.row as usize].position =
                        [value[0] as f32, value[1] as f32, value[2] as f32];
                    let index = key.index() as usize;
                    if !metas[index].transform_dirty {
                        metas[index].transform_dirty = true;
                        dirty_keys.push(*key);
                    }
                    metas[index].revision = revision;
                }
            } else {
                for ((key, meta), value) in self.batch_meta_scratch.iter().zip(values) {
                    let column = self.archetypes[meta.archetype as usize]
                        .columns
                        .get_mut(&component)
                        .expect("已校验批字段组件");
                    let transforms = column
                        .as_any_mut()
                        .downcast_mut::<Vec<Transform>>()
                        .expect("内建 Transform 列类型不匹配");
                    transforms[meta.row as usize].position =
                        [value[0] as f32, value[1] as f32, value[2] as f32];
                    let index = key.index() as usize;
                    if !self.metas[index].transform_dirty {
                        self.metas[index].transform_dirty = true;
                        self.transform_dirty_keys.push(*key);
                    }
                    self.metas[index].revision = revision;
                }
            }
            return Ok(true);
        }
        for (entity, value) in entities.iter().zip(values) {
            let (_, meta) = self
                .meta_by_id(*entity)
                .ok_or_else(|| format!("实体不存在：{entity}"))?;
            let column = self.archetypes[meta.archetype as usize]
                .columns
                .get(&component)
                .ok_or_else(|| format!("实体 {entity} 没有组件 {component}"))?;
            column
                .validate_field(meta.row as usize, field, &Value::Vec3(*value))
                .map_err(|message| format!("{component}.{field}：{message}"))?;
        }
        if component == Transform::ID {
            self.invalidate_transform_cache();
            self.physics_sleeping.clear();
        }
        if component == Parent::ID {
            self.bump_hierarchy_epoch();
        }
        if component == PhysicsBody::ID {
            self.physics_body_epoch = self.physics_body_epoch.wrapping_add(1);
        }
        if component == crate::Script::ID {
            self.script_epoch = self.script_epoch.wrapping_add(1);
        }
        let revision = self.bump_revision();
        for (entity, value) in entities.iter().zip(values) {
            let (_, meta) = self.meta_by_id(*entity).expect("已校验批字段实体");
            self.archetypes[meta.archetype as usize]
                .columns
                .get_mut(&component)
                .expect("已校验批字段组件")
                .set_field(meta.row as usize, field, &Value::Vec3(*value))?;
            if component == Transform::ID {
                self.mark_transform_dirty_by_id_no_invalidate(*entity);
            }
            self.touch(*entity, revision);
        }
        Ok(true)
    }

    /// 直接按数值模式写入 Transform.position。模式在宿主侧求值并与列写入合并，
    /// 只保留一次实体定位和一次列遍历。其它字段仍回到 `set_vec3` 的通用路径。
    pub fn try_apply_batch_vec3_formula(
        &mut self,
        entities: &[EntityId],
        component: ComponentId,
        field: &str,
        formula: BatchVec3Formula,
    ) -> Result<bool, String> {
        if component != Transform::ID || field != "position" || self.attachments.is_some() {
            return Ok(false);
        }
        let cache_valid = self.batch_meta_hierarchy_epoch == self.hierarchy_epoch
            && self.batch_meta_script_epoch == self.script_epoch
            && self.batch_meta_members == entities;
        if !cache_valid {
            self.batch_meta_members.clear();
            self.batch_meta_members.extend_from_slice(entities);
            self.batch_meta_scratch.clear();
            if self.batch_meta_scratch.capacity() < entities.len() {
                self.batch_meta_scratch
                    .reserve(entities.len() - self.batch_meta_scratch.capacity());
            }
            for entity in entities {
                let key = self
                    .key(*entity)
                    .ok_or_else(|| format!("实体不存在：{entity}"))?;
                let meta = self
                    .meta(key)
                    .ok_or_else(|| format!("实体不存在：{entity}"))?;
                if !self.archetypes[meta.archetype as usize]
                    .columns
                    .contains_key(&component)
                {
                    return Err(format!("实体 {entity} 没有组件 {component}"));
                }
                self.batch_meta_scratch.push((key, meta));
            }
            self.batch_meta_hierarchy_epoch = self.hierarchy_epoch;
            self.batch_meta_script_epoch = self.script_epoch;
        }
        self.invalidate_transform_cache();
        self.physics_sleeping.clear();
        let revision = self.bump_revision();
        let archetype = self
            .batch_meta_scratch
            .first()
            .map(|(_, meta)| meta.archetype);
        let homogeneous = archetype.is_some_and(|archetype| {
            self.batch_meta_scratch
                .iter()
                .all(|(_, meta)| meta.archetype == archetype)
        });
        if let Some(archetype) = archetype.filter(|_| homogeneous) {
            let column = self.archetypes[archetype as usize]
                .columns
                .get_mut(&component)
                .expect("已校验批字段组件");
            let transforms = column
                .as_any_mut()
                .downcast_mut::<Vec<Transform>>()
                .expect("内建 Transform 列类型不匹配");
            let metas = &mut self.metas;
            let dirty_keys = &mut self.transform_dirty_keys;
            for (row, (key, meta)) in self.batch_meta_scratch.iter().enumerate() {
                let value = formula.value(row);
                transforms[meta.row as usize].position =
                    [value[0] as f32, value[1] as f32, value[2] as f32];
                let index = key.index() as usize;
                if !metas[index].transform_dirty {
                    metas[index].transform_dirty = true;
                    dirty_keys.push(*key);
                }
                metas[index].revision = revision;
            }
        } else {
            for (row, (key, meta)) in self.batch_meta_scratch.iter().enumerate() {
                let value = formula.value(row);
                let column = self.archetypes[meta.archetype as usize]
                    .columns
                    .get_mut(&component)
                    .expect("已校验批字段组件");
                let transforms = column
                    .as_any_mut()
                    .downcast_mut::<Vec<Transform>>()
                    .expect("内建 Transform 列类型不匹配");
                transforms[meta.row as usize].position =
                    [value[0] as f32, value[1] as f32, value[2] as f32];
                let index = key.index() as usize;
                if !self.metas[index].transform_dirty {
                    self.metas[index].transform_dirty = true;
                    self.transform_dirty_keys.push(*key);
                }
                self.metas[index].revision = revision;
            }
        }
        Ok(true)
    }

    /// 批脚本的同根字段写入不需要公开事务的 before-image。先完整校验，再用一次
    /// revision 和一次组件级失效标记写入列，保持脚本帧末的事务语义并跳过逐条计划快照。
    pub fn try_apply_batch_set_fields(&mut self, commands: &[Command]) -> Result<bool, String> {
        let Some(Command::SetField {
            component, field, ..
        }) = commands.first()
        else {
            return Ok(false);
        };
        if is_nested(field) || self.attachments.is_some() {
            return Ok(false);
        }
        for command in commands {
            let Command::SetField {
                entity,
                component: current_component,
                field: current_field,
                value,
            } = command
            else {
                return Ok(false);
            };
            if current_component != component || current_field != field {
                return Ok(false);
            }
            let (_, meta) = self
                .meta_by_id(*entity)
                .ok_or_else(|| format!("实体不存在：{entity}"))?;
            let column = self.archetypes[meta.archetype as usize]
                .columns
                .get(component)
                .ok_or_else(|| format!("实体 {entity} 没有组件 {component}"))?;
            column
                .validate_field(meta.row as usize, field, value)
                .map_err(|message| format!("{component}.{field}：{message}"))?;
        }

        if *component == Parent::ID {
            self.bump_hierarchy_epoch();
        }
        if *component == Transform::ID {
            self.invalidate_transform_cache();
            self.physics_sleeping.clear();
        }
        if *component == PhysicsBody::ID {
            self.physics_body_epoch = self.physics_body_epoch.wrapping_add(1);
        }
        if *component == crate::Script::ID {
            self.script_epoch = self.script_epoch.wrapping_add(1);
        }
        let revision = self.bump_revision();
        for command in commands {
            let Command::SetField { entity, value, .. } = command else {
                unreachable!("已校验批字段命令")
            };
            let (_, meta) = self.meta_by_id(*entity).expect("已校验批字段实体");
            self.archetypes[meta.archetype as usize]
                .columns
                .get_mut(component)
                .expect("已校验批字段组件")
                .set_field(meta.row as usize, field, value)?;
            if *component == Transform::ID {
                self.mark_transform_dirty_by_id_no_invalidate(*entity);
            }
            self.touch(*entity, revision);
        }
        Ok(true)
    }

    pub fn get_field(&self, id: EntityId, component: ComponentId, field: &str) -> Option<Value> {
        let (_, meta) = self.meta_by_id(id)?;
        self.archetypes
            .get(meta.archetype as usize)?
            .columns
            .get(&component)?
            .read_field(meta.row as usize, field)
    }

    /// 单字段写入：结构不变，revision +1，实体 revision 跟着更新。
    pub fn set_field(
        &mut self,
        id: EntityId,
        component: ComponentId,
        field: &str,
        value: &Value,
    ) -> Result<(), String> {
        self.set_field_raw(id, component, field, value)?;
        let revision = self.bump_revision();
        self.touch(id, revision);
        Ok(())
    }

    pub(crate) fn set_field_raw(
        &mut self,
        id: EntityId,
        component: ComponentId,
        field: &str,
        value: &Value,
    ) -> Result<Value, String> {
        if component == Parent::ID {
            self.bump_hierarchy_epoch();
        }
        if component == crate::Transform::ID {
            self.mark_transform_dirty_by_id(id);
            self.invalidate_transform_cache();
            self.physics_sleeping.clear();
        }
        if component == PhysicsBody::ID {
            self.physics_body_epoch = self.physics_body_epoch.wrapping_add(1);
        }
        if component == crate::Script::ID {
            self.script_epoch = self.script_epoch.wrapping_add(1);
        }
        let (_, meta) = self
            .meta_by_id(id)
            .ok_or_else(|| format!("实体不存在：{id}"))?;
        let column = self.archetypes[meta.archetype as usize]
            .columns
            .get_mut(&component)
            .ok_or_else(|| format!("实体 {id} 没有组件 {component}"))?;
        column
            .write_field(meta.row as usize, field, value)
            .map_err(FieldEditError::message)
    }
}
