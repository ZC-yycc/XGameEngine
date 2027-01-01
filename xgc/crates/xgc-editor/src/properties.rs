//! Inspector 的反射快照与写入事务。元数据取自项目注册表，历史与命令仍由 EditorState 和世界维护。
use crate::{ComponentRow, EditorState};
use std::{path::PathBuf, sync::Arc};
use xgc_base::EntityId;
use xgc_reflect::{Component, FieldPath, FieldSchema, Value};
use xgc_world::{
    AudioGain, Command, ComponentId, GlobalTransform, Material, Name, Parent, ParticleEmitter,
    PhysicsBody, Plan, PrefabInstance, Transform, UiInteraction, UiLayout, World,
};

pub mod compare;
pub mod components;
pub mod containers;
pub(super) mod help;
pub mod inspector;
pub mod methods;
pub mod numeric;
pub mod plugins;

#[cfg(test)]
mod parity;
#[cfg(test)]
mod structure_tests;
#[cfg(test)]
mod tests;

/// 写回预览和属性详情使用相同的字段表示。
pub fn describe(value: &Value) -> String {
    let numbers = |v: &[f64]| {
        format!(
            "[{}]",
            v.iter().map(f64::to_string).collect::<Vec<_>>().join(", ")
        )
    };
    match value {
        Value::String(s) if s.is_empty() => "\"\"".into(),
        Value::String(s) => s.clone(),
        Value::Bool(v) => v.to_string(),
        Value::F64(v) => v.to_string(),
        Value::I64(v) => v.to_string(),
        Value::Entity(v) => format!("#{v}"),
        Value::Vec2(v) => numbers(v),
        Value::Vec3(v) => numbers(v),
        Value::Vec4(v) | Value::Quat(v) => numbers(v),
        Value::List(items) => format!(
            "[{}]",
            items.iter().map(describe).collect::<Vec<_>>().join(", ")
        ),
        Value::Struct(map) | Value::Map(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, v)| format!("{key}: {}", describe(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Enum { variant, payload } => format!("{variant}({})", describe(payload)),
    }
}

/// 选择、换世界、撤销与重做使 edit_context 失效，即使世界的修订号恰好相同。
/// 普通命令只改变修订号。一次拖动只接纳它自己上次成功提交后的修订。
#[derive(Clone)]
struct Context {
    edit: Arc<()>,
    revision: u64,
    pin: Option<EntityId>,
    play: Option<u64>,
}

impl Context {
    fn capture(state: &EditorState) -> Self {
        Self {
            edit: state.edit_context.clone(),
            revision: state.world().revision(),
            pin: state.inspector_pin(),
            play: state.play_scene_generation(),
        }
    }

    fn current(&self, state: &EditorState) -> bool {
        Arc::ptr_eq(&self.edit, &state.edit_context)
            && self.play == state.play_scene_generation()
            && self.pin == state.inspector_pin()
            && (self.play.is_some() || self.revision == state.world().revision())
    }
}

/// 键名和方法参数属于具体的编辑上下文，不能由重开后的同号对象继承。
#[derive(Clone)]
pub struct Draft<T> {
    context: Context,
    value: T,
}

impl<T> Draft<T> {
    pub fn new(state: &EditorState, value: T) -> Self {
        Self {
            context: Context::capture(state),
            value,
        }
    }

    pub fn take(self, state: &EditorState) -> Option<T> {
        self.context.current(state).then_some(self.value)
    }
}

pub enum Change<'a> {
    Structure(containers::Structure<'a>),
    Adjust(Value),
    /// 本次输入的增量步数，键盘和拖动共用字段的步长与范围。
    Step(i32),
    Reset,
    Use(EntityId),
}

/// 同一个数值手势复用一次 FieldTransaction，键入、重置和采用另一项的值各发起一次。
pub struct FieldTransaction {
    context: Context,
    entity: Option<EntityId>,
    component: ComponentId,
    path: String,
    submitted: bool,
}

impl FieldTransaction {
    pub fn begin(
        state: &EditorState,
        entity: Option<EntityId>,
        component: u32,
        path: String,
    ) -> Self {
        Self {
            context: Context::capture(state),
            entity,
            component: ComponentId(component),
            path,
            submitted: false,
        }
    }

    pub fn matches(&self, entity: Option<EntityId>, component: u32, path: &str) -> bool {
        self.entity == entity && self.component == ComponentId(component) && self.path == path
    }

    // 预览世界和正式提交共用权限检查、字段校验及层级计划。只有正式提交写入历史。
    fn prepare(
        &self,
        state: &EditorState,
        change: Change<'_>,
    ) -> Result<Option<(Plan, usize)>, String> {
        if state.is_playing() {
            return Err("Read-only during Play".into());
        }
        if !self.context.current(state) || self.entity != state.inspected() {
            return Err("Property target changed. Start again.".into());
        }
        let (plan, count) = if let Some(id) = self.entity {
            let world = state.world();
            let key = world.key(id).ok_or("Object no longer exists")?;
            if derived(self.component.0, |component| {
                world.has_component(key, component)
            }) || matches!(self.component, Parent::ID | PrefabInstance::ID)
            {
                return Err("Read-only property".into());
            }
            let path = FieldPath::parse(&self.path).map_err(|_| "Invalid property path")?;
            let root = state
                .component_registry()
                .get(self.component)
                .and_then(|schema| schema.fields.iter().find(|f| f.name == path.root()))
                .ok_or("Unknown property")?;
            let schema = path
                .writable_schema(root)
                .map_err(|_| "Read-only or unknown property")?;
            let current = world
                .get_field(id, self.component, &self.path)
                .ok_or("Missing property")?;
            let value = match change {
                Change::Structure(operation) => operation
                    .apply(schema, &current)
                    .ok_or("Invalid change to this property.")?,
                Change::Adjust(value) => numeric::checked(schema, value)?,
                Change::Step(steps) => numeric::stepped(schema, &current, steps)?,
                _ => return Err("Select a common field".into()),
            };
            if self.component == PhysicsBody::ID && is_dimension(&self.path) {
                validate_body(state.world(), id, &self.path, &value)?;
            }
            // 原值再次提交不能写入新修订或清空重做分支。
            if current == value {
                return Ok(None);
            }
            let plan = state.field_plan(id, self.component.0, &self.path, value)?;
            (plan, 1)
        } else {
            self.group_plan(state, change)?
        };
        if plan.is_valid() && plan.is_empty() {
            return Ok(None);
        }
        Ok(Some((plan, count)))
    }

    pub fn commit(&mut self, state: &mut EditorState, change: Change<'_>) -> Result<usize, String> {
        let Some((plan, count)) = self.prepare(state, change)? else {
            return Ok(0);
        };
        if self.submitted {
            state.apply_gesture_plan(&plan)?;
        } else {
            state.apply_edit_plan(&plan)?;
        }
        self.submitted = true;
        self.context.revision = state.world().revision();
        Ok(count)
    }

    fn group_plan(&self, state: &EditorState, change: Change<'_>) -> Result<(Plan, usize), String> {
        let ids = state.group();
        let Some(&first) = ids.first() else {
            return Err("Select the objects again".into());
        };
        let component = self.component;
        let schema = state
            .component_registry()
            .get(component)
            .and_then(|c| c.fields.iter().find(|field| field.name == self.path))
            .filter(|schema| replaceable(component.0, schema))
            .ok_or("This field is not available for group editing")?;
        let world = state.world();
        let read = |id| {
            world
                .get_field(id, component, &schema.name)
                .ok_or_else(|| format!("Missing field on #{id}"))
        };
        let (anchor, value) = match change {
            Change::Adjust(value) => (Some(read(first)?), numeric::checked(schema, value)?),
            Change::Step(steps) => {
                let anchor = read(first)?;
                let value = numeric::stepped(schema, &anchor, steps)?;
                // 首项已经到达边界时，继续向外拖动不能覆盖其他选中对象的不同值。
                if value == anchor {
                    return Ok((world.plan(vec![]), 0));
                }
                (Some(anchor), value)
            }
            Change::Use(id) if ids.contains(&id) => (None, read(id)?),
            Change::Use(_) => return Err("Select the source object first".into()),
            Change::Reset => (None, schema.default.clone()),
            Change::Structure(_) => return Err("Select one object to edit this property.".into()),
        };
        let mut edits = Vec::new();
        for &id in ids {
            let old = read(id)?;
            let value = adjust(anchor.as_ref(), &value, &old);
            if !schema.fits(&value) {
                return Err(format!("Invalid value for #{id}"));
            }
            if value != old {
                edits.push((id, value));
            }
        }
        let count = edits.len();
        // 父子同时被选中时必须先收齐所有局部改动，再一次传播整个子树。
        let commands = if component == Transform::ID && !edits.is_empty() {
            world.plan_local_transform_field(&schema.name, &edits)?
        } else {
            edits
                .into_iter()
                .map(|(entity, value)| Command::SetField {
                    entity,
                    component,
                    field: schema.name.clone(),
                    value,
                })
                .collect()
        };
        let plan = world.plan(commands);
        if !plan.is_valid() {
            return Err("Cannot edit the complete selection".into());
        }
        Ok((plan, count))
    }
}

/// 单独存在的世界变换仍是作者输入。有局部变换时才由层级求值。
pub fn derived(component: u32, has: impl Fn(ComponentId) -> bool) -> bool {
    let id = ComponentId(component);
    id == AudioGain::ID
        || (matches!(id, UiInteraction::ID | UiLayout::ID) && has(xgc_world::UiElement::ID))
        || (id == GlobalTransform::ID && has(Transform::ID))
}

pub fn is_dimension(path: &str) -> bool {
    matches!(path, "radius" | "half_height" | "half_extents")
}

fn validate_body(world: &World, entity: EntityId, path: &str, value: &Value) -> Result<(), String> {
    let body = world
        .key(entity)
        .and_then(|key| world.get::<PhysicsBody>(key))
        .ok_or("Missing rigid body")?;
    // 不把 0 截成肉眼看不出的极小正数。已有多处错误仍允许逐个改正。
    if body.validate_dimensions().is_ok() {
        let mut candidate = body.clone();
        candidate.set_field(path, value)?;
        candidate.validate_dimensions()?;
    }
    Ok(())
}

impl EditorState {
    /// 保留第一项的声明顺序。对照允许显示只读字段，不因此获得批量写权限。
    pub fn common_properties(&self) -> Vec<ComponentRow> {
        let Some((&first, rest)) = self.group().split_first() else {
            return vec![];
        };
        if self.inspector_pin().is_some() {
            return vec![];
        }
        let world = self.world();
        let mut rows = self.inspector_for(first);
        rows.retain(|row| {
            rest.iter().all(|&id| {
                world
                    .key(id)
                    .is_some_and(|k| world.has_component(k, ComponentId(row.id)))
            })
        });
        rows
    }

    pub fn mixed_value(&self, component: u32, path: &str, first: &Value) -> bool {
        self.group().iter().skip(1).any(|&id| {
            self.world()
                .get_field(id, ComponentId(component), path)
                .as_ref()
                != Some(first)
        })
    }
}

fn adjust(anchor: Option<&Value>, value: &Value, current: &Value) -> Value {
    use Value::*;
    match (anchor, value, current) {
        (Some(Vec2(a)), Vec2(b), Vec2(c)) => Vec2(changed_axes(a, b, c)),
        (Some(Vec3(a)), Vec3(b), Vec3(c)) => Vec3(changed_axes(a, b, c)),
        (Some(Vec4(a)), Vec4(b), Vec4(c)) => Vec4(changed_axes(a, b, c)),
        (Some(Quat(a)), Quat(b), Quat(c)) => Quat(changed_axes(a, b, c)),
        _ => value.clone(),
    }
}

pub fn replaceable(component: u32, schema: &FieldSchema) -> bool {
    if schema.read_only
        || schema.asset.is_some()
        || [
            GlobalTransform::ID,
            Parent::ID,
            PrefabInstance::ID,
            UiLayout::ID,
            UiInteraction::ID,
            AudioGain::ID,
            PhysicsBody::ID,
            Material::ID,
            ParticleEmitter::ID,
        ]
        .contains(&ComponentId(component))
    {
        return false;
    }
    match schema.default {
        Value::Bool(_)
        | Value::I64(_)
        | Value::F64(_)
        | Value::Vec2(_)
        | Value::Vec3(_)
        | Value::Vec4(_)
        | Value::Quat(_) => true,
        // 字符串还可能代表资产、脚本、形状或枚举。只给明确是普通文本的字段开放批量输入。
        Value::String(_) => component == Name::ID.0,
        _ => false,
    }
}

fn changed_axes<const N: usize>(old: &[f64; N], new: &[f64; N], base: &[f64; N]) -> [f64; N] {
    std::array::from_fn(|i| if old[i] != new[i] { new[i] } else { base[i] })
}

/// 只在展开详情时读取来源，提交时重算计划并与已展示的版本比较。
pub struct Details {
    pub entity: EntityId,
    pub component: u32,
    pub path: String,
    context: Context,
    pub(crate) source: Option<Result<(PathBuf, Plan), String>>,
}

impl Details {
    pub fn is_stale(&self, state: &EditorState) -> bool {
        !self.context.current(state) || state.inspected() != Some(self.entity)
    }
    pub fn open(
        state: &EditorState,
        entity: EntityId,
        component: u32,
        path: String,
        writable: bool,
    ) -> Self {
        let source = (writable && state.can_revert_at(entity))
            .then(|| state.prefab_field_plan(entity, component, &path));
        Self {
            entity,
            component,
            path,
            context: Context::capture(state),
            source,
        }
    }

    pub fn apply(self, state: &mut EditorState) -> Result<String, String> {
        if self.is_stale(state) {
            return Err("Instance or selection changed. Open the field again.".into());
        }
        let (old_path, old) = self.source.ok_or("View the prefab source first")??;
        let (path, plan) = state.prefab_field_plan(self.entity, self.component, &self.path)?;
        if path != old_path
            || plan.base_revision != old.base_revision
            || plan.commands != old.commands
        {
            return Err("Instance or prefab changed. Open the field again.".into());
        }
        if !plan.is_empty() {
            state.apply_edit_plan(&plan)?;
        }
        Ok(format!("Reverted {}", self.path))
    }
}

// 只缩短能无损往返的 f32 分量，保留插件真正的双精度值。
pub fn vector_summary(value: &Value) -> Option<String> {
    let axes: &[f64] = match value {
        Value::Vec2(v) => v,
        Value::Vec3(v) => v,
        Value::Vec4(v) | Value::Quat(v) => v,
        _ => return None,
    };
    let numbers = axes
        .iter()
        .map(|&v| {
            if f64::from(v as f32) == v {
                (v as f32).to_string()
            } else {
                v.to_string()
            }
        })
        .collect::<Vec<_>>();
    Some(format!("[{}]", numbers.join(", ")))
}
