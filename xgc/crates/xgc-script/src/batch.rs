//! 批回调只在当前固定步内借用同一份世界，字段写入交给常规事务。

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    rc::Rc,
    sync::LazyLock,
};

use mlua::{Function, Table, Value as LuaValue};
use xgc_base::EntityId;
use xgc_world::{
    builtin_registry, BatchVec3Axis, BatchVec3Formula, Command, ComponentId, FieldPath,
    FieldSchema, Registry, Value, World,
};

use crate::{lua_value, LuaHost};

pub(super) struct BatchModule {
    pub(super) name: String,
    pub(super) update: Function,
    factory: Function,
    pub(super) members: Vec<EntityId>,
    fast_values: Vec<Option<Value>>,
    fast_vec3_key: Option<(ComponentId, &'static str)>,
    fast_vec3_values: Vec<[f64; 3]>,
    fast_vec3_formula: Option<BatchVec3Formula>,
    resolved: RefCell<HashMap<String, Rc<BatchField<'static>>>>,
}

type BatchKey = (EntityId, ComponentId, &'static str);
type Vec3BatchKey = (ComponentId, &'static str);
type OwnedVec3Batch = (Vec3BatchKey, Vec<[f64; 3]>, Option<BatchVec3Formula>);
type Vec3BatchParts<'a> = (Vec3BatchKey, &'a [EntityId], &'a [[f64; 3]]);
type Vec3FormulaArgs = (
    Table,
    mlua::String,
    mlua::String,
    f64,
    f64,
    usize,
    mlua::String,
    f64,
    f64,
    usize,
    mlua::String,
    f64,
    f64,
    usize,
);

/// 单根字段批写的按行暂存。常见批脚本每个实体只写同一个字段，按行槽位可以
/// 避免为每次写入分配 BTreeMap 节点。遇到多字段或嵌套字段时立即转回通用表，
/// 因而不改变批 API 的通用语义。
struct BatchWrites {
    generic: BTreeMap<BatchKey, Value>,
    fast_key: Option<(ComponentId, &'static str)>,
    fast_values: Vec<Option<Value>>,
    fast_vec3_key: Option<(ComponentId, &'static str)>,
    fast_vec3_values: Vec<[f64; 3]>,
    fast_vec3_formula: Option<BatchVec3Formula>,
    fast_disabled: bool,
}

impl BatchWrites {
    fn new(
        member_count: usize,
        mut fast_values: Vec<Option<Value>>,
        mut fast_vec3_values: Vec<[f64; 3]>,
    ) -> Self {
        fast_values.clear();
        fast_values.resize_with(member_count, || None);
        fast_vec3_values.clear();
        fast_vec3_values.resize(member_count, [0.0; 3]);
        Self {
            generic: BTreeMap::new(),
            fast_key: None,
            fast_values,
            fast_vec3_key: None,
            fast_vec3_values,
            fast_vec3_formula: None,
            fast_disabled: false,
        }
    }

    fn get(&mut self, row: usize, key: BatchKey) -> Option<&Value> {
        if self.fast_key == Some((key.1, key.2)) {
            if let Some(formula) = self.fast_vec3_formula {
                let value = formula.value(row);
                self.fast_vec3_values[row] = value;
                self.fast_values[row] = Some(Value::Vec3(value));
            }
        }
        if !self.fast_disabled && self.fast_key == Some((key.1, key.2)) {
            return self.fast_values[row].as_ref();
        }
        self.generic.get(&key)
    }

    fn promote_fast(&mut self, members: &[EntityId]) {
        self.materialize_formula_values();
        self.fast_vec3_key = None;
        self.fast_vec3_formula = None;
        let Some((component, field)) = self.fast_key.take() else {
            self.fast_disabled = true;
            return;
        };
        for (row, value) in self.fast_values.drain(..).enumerate() {
            if let Some(value) = value {
                self.generic.insert((members[row], component, field), value);
            }
        }
        self.fast_disabled = true;
    }

    fn insert(
        &mut self,
        row: usize,
        entity: EntityId,
        field: &BatchField<'static>,
        value: Value,
        members: &[EntityId],
    ) {
        if self.fast_vec3_formula.is_some() {
            self.materialize_formula_values();
        }
        self.fast_vec3_key = None;
        self.fast_vec3_formula = None;
        let key = field.key(entity);
        if field.path.is_none() && !self.fast_disabled {
            let fast_key = (key.1, key.2);
            if self.fast_key.is_none() {
                self.fast_key = Some(fast_key);
            }
            if self.fast_key == Some(fast_key) {
                self.fast_values[row] = Some(value);
                return;
            }
            self.promote_fast(members);
        } else if field.path.is_some() && !self.fast_disabled {
            self.promote_fast(members);
        }
        self.generic.insert(key, value);
    }

    fn insert_vec3(
        &mut self,
        row: usize,
        entity: EntityId,
        field: &BatchField<'static>,
        value: [f64; 3],
        members: &[EntityId],
    ) {
        self.insert(row, entity, field, Value::Vec3(value), members);
        if !self.fast_disabled
            && self.generic.is_empty()
            && self.fast_key == Some((field.component, &field.root.name))
        {
            self.fast_vec3_key = Some((field.component, &field.root.name));
            self.fast_vec3_values[row] = value;
        }
    }

    fn replace_fast_vec3(&mut self, field: &BatchField<'static>, members: &[EntityId]) -> bool {
        if field.path.is_some() || self.fast_disabled || !self.generic.is_empty() {
            return false;
        }
        let key = (field.component, field.root.name.as_str());
        match self.fast_key {
            None => self.fast_key = Some(key),
            Some(current) if current != key => {
                self.promote_fast(members);
                return false;
            }
            Some(_) => {}
        }
        self.fast_vec3_key = Some(key);
        self.fast_vec3_formula = None;
        for (slot, value) in self.fast_vec3_values.iter().copied().enumerate() {
            self.fast_values[slot] = Some(Value::Vec3(value));
        }
        true
    }

    fn replace_fast_vec3_formula(
        &mut self,
        field: &BatchField<'static>,
        members: &[EntityId],
        formula: BatchVec3Formula,
    ) -> bool {
        if field.path.is_some() || self.fast_disabled || !self.generic.is_empty() {
            return false;
        }
        let key = (field.component, field.root.name.as_str());
        match self.fast_key {
            None => self.fast_key = Some(key),
            Some(current) if current != key => {
                self.promote_fast(members);
                return false;
            }
            Some(_) => {}
        }
        self.fast_vec3_key = Some(key);
        self.fast_vec3_formula = Some(formula);
        true
    }

    fn materialize_formula_values(&mut self) {
        let Some(formula) = self.fast_vec3_formula.take() else {
            return;
        };
        for (row, value) in self.fast_values.iter_mut().enumerate() {
            *value = Some(Value::Vec3(formula.value(row)));
        }
    }

    fn take_fast_vec3(&mut self) -> Option<OwnedVec3Batch> {
        let key = self.fast_vec3_key.take()?;
        if self.fast_disabled || !self.generic.is_empty() || self.fast_key != Some(key) {
            return None;
        }
        self.fast_values.fill(None);
        Some((
            key,
            std::mem::take(&mut self.fast_vec3_values),
            self.fast_vec3_formula.take(),
        ))
    }

    fn into_commands(
        mut self,
        members: &[EntityId],
        commands: &mut Vec<Command>,
    ) -> Vec<Option<Value>> {
        if let Some((component, field)) = self.fast_key {
            for (row, value) in self.fast_values.iter_mut().enumerate() {
                if let Some(value) = value.take() {
                    commands.push(Command::SetField {
                        entity: members[row],
                        component,
                        field: field.to_owned(),
                        value,
                    });
                }
            }
        }
        commands.extend(
            self.generic
                .into_iter()
                .map(|((entity, component, field), value)| Command::SetField {
                    entity,
                    component,
                    field: field.to_owned(),
                    value,
                }),
        );
        self.fast_values.clear();
        self.fast_values
    }
}

impl BatchModule {
    pub(super) fn new(name: String, host: &LuaHost, update: Function) -> Result<Self, String> {
        let factory = host
            .lua
            .load(BATCH_FACTORY)
            .set_name("=xgc:batch")
            .eval::<Function>()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            name,
            update,
            factory,
            members: Vec::new(),
            fast_values: Vec::new(),
            fast_vec3_key: None,
            fast_vec3_values: Vec::new(),
            fast_vec3_formula: None,
            resolved: RefCell::new(HashMap::new()),
        })
    }

    pub(super) fn run(
        &mut self,
        host: &LuaHost,
        world: &World,
        commands: &mut Vec<Command>,
    ) -> Result<(), String> {
        self.fast_vec3_key = None;
        self.fast_vec3_formula = None;
        let writes = RefCell::new(BatchWrites::new(
            self.members.len(),
            std::mem::take(&mut self.fast_values),
            std::mem::take(&mut self.fast_vec3_values),
        ));
        let resolved = &self.resolved;
        let selected = Cell::new(None::<(usize, EntityId)>);
        let members = &self.members;
        let active = || selected.get().ok_or_else(|| runtime_error("批行尚未选定"));
        host.with_budget(
            || format!("批脚本 {} 执行失败", self.name),
            || {
                host.lua.scope(|scope| {
                    let get =
                        scope.create_function(|lua, (_row, name): (Table, mlua::String)| {
                            let (row, entity) = active()?;
                            let name = name.to_str()?;
                            let field = resolve_batch_field(resolved, &name)?;
                            if let Some(staged) = writes.borrow_mut().get(row, field.key(entity)) {
                                return field.to_lua(lua, staged);
                            }
                            world
                                .get_field(entity, field.component, &field.root.name)
                                .map_or(Ok(LuaValue::Nil), |value| field.to_lua(lua, &value))
                        })?;
                    let set = scope.create_function(
                        |_, (_row, name, value): (Table, mlua::String, LuaValue)| {
                            let (row, entity) = active()?;
                            let name = name.to_str()?;
                            let field = resolve_batch_field(resolved, &name)?;
                            let value = lua_value::lua_to_field_value(value, field.schema)?;
                            let key = field.key(entity);
                            let mut writes = writes.borrow_mut();
                            let value = if let Some(path) = &field.path {
                                // 整根覆盖才能让随后读写其他子路径也看见本次回调的改动。
                                let mut root = writes
                                    .get(row, key)
                                    .cloned()
                                    .map_or_else(|| field.read_root(world, entity), Ok)?;
                                path.replace(&mut root, value).map_err(runtime_error)?;
                                root
                            } else {
                                if writes.get(row, key).is_none() {
                                    field.read_root(world, entity)?;
                                }
                                value
                            };
                            writes.insert(row, entity, &field, value, members);
                            Ok(())
                        },
                    )?;
                    let set_vec3 =
                        scope.create_function(
                            |_,
                             (_batch, name, xs, ys, zs): (
                                Table,
                                mlua::String,
                                Table,
                                Table,
                                Table,
                            )| {
                                let name = name.to_str()?;
                                let field = resolve_batch_field(resolved, &name)?;
                                if field.path.is_some() || field.schema.ty != "vec3" {
                                    return Err(runtime_error(format!(
                                        "批字段 {} 不是可批量写入的 vec3 根字段",
                                        name
                                    )));
                                }
                                // Lua 的 sequence_values 每个元素都会创建一次栈保护。批
                                // 基准的三个数组都是紧凑序列时，for_each_value 可以把锁和
                                // 栈保护提升到整段，避免在 3 万个元素上重复进入 C API。
                                // raw_len 不足或超出成员数时保留旧的逐项读取语义，尤其是
                                // 额外元素仍然被忽略，缺项和非数字仍报告原错误。
                                let fast_sequence = xs.raw_len() == members.len()
                                    && ys.raw_len() == members.len()
                                    && zs.raw_len() == members.len();
                                let mut writes = writes.borrow_mut();
                                if fast_sequence {
                                    let mut read_axis = |table: &Table, axis: usize| {
                                        let mut row = 0;
                                        table
                                            .for_each_value(|value: f64| {
                                                writes.fast_vec3_values[row][axis] = value;
                                                row += 1;
                                                Ok(())
                                            })
                                            .map_err(|_| runtime_error("批 vec3 数组必须只含数字"))
                                    };
                                    read_axis(&xs, 0)?;
                                    read_axis(&ys, 1)?;
                                    read_axis(&zs, 2)?;
                                    if !writes.replace_fast_vec3(&field, members) {
                                        for row in 0..members.len() {
                                            let entity = members[row];
                                            let value = writes.fast_vec3_values[row];
                                            writes.insert_vec3(row, entity, &field, value, members);
                                        }
                                    }
                                } else {
                                    let mut xs = xs.sequence_values::<f64>();
                                    let mut ys = ys.sequence_values::<f64>();
                                    let mut zs = zs.sequence_values::<f64>();
                                    for row in 0..members.len() {
                                        let value = [
                                            xs.next()
                                                .transpose()
                                                .map_err(|_| {
                                                    runtime_error("批 vec3 数组必须只含数字")
                                                })?
                                                .ok_or_else(|| {
                                                    runtime_error("批 vec3 数组必须只含数字")
                                                })?,
                                            ys.next()
                                                .transpose()
                                                .map_err(|_| {
                                                    runtime_error("批 vec3 数组必须只含数字")
                                                })?
                                                .ok_or_else(|| {
                                                    runtime_error("批 vec3 数组必须只含数字")
                                                })?,
                                            zs.next()
                                                .transpose()
                                                .map_err(|_| {
                                                    runtime_error("批 vec3 数组必须只含数字")
                                                })?
                                                .ok_or_else(|| {
                                                    runtime_error("批 vec3 数组必须只含数字")
                                                })?,
                                        ];
                                        let entity = members[row];
                                        writes.insert_vec3(row, entity, &field, value, members);
                                    }
                                }
                                Ok(())
                            },
                        )?;
                    let set_vec3_pattern = scope.create_function(
                        |_, (_batch, name, pattern): (Table, mlua::String, Table)| {
                            let name = name.to_str()?;
                            let field = resolve_batch_field(resolved, &name)?;
                            if field.path.is_some() || field.schema.ty != "vec3" {
                                return Err(runtime_error(format!(
                                    "批字段 {} 不是可批量写入的 vec3 根字段",
                                    name
                                )));
                            }
                            let x = Vec3Pattern::read(&pattern, "x")?;
                            let y = Vec3Pattern::read(&pattern, "y")?;
                            let z = Vec3Pattern::read(&pattern, "z")?;
                            let mut writes = writes.borrow_mut();
                            for row in 0..members.len() {
                                writes.fast_vec3_values[row] =
                                    [x.value(row), y.value(row), z.value(row)];
                            }
                            if !writes.replace_fast_vec3(&field, members) {
                                for row in 0..members.len() {
                                    let entity = members[row];
                                    let value = writes.fast_vec3_values[row];
                                    writes.insert_vec3(row, entity, &field, value, members);
                                }
                            }
                            Ok(())
                        },
                    )?;
                    let set_vec3_formula = scope.create_function(
                        |_,
                         (
                            _batch,
                            name,
                            x_kind,
                            x_a,
                            x_b,
                            x_period,
                            y_kind,
                            y_a,
                            y_b,
                            y_period,
                            z_kind,
                            z_a,
                            z_b,
                            z_period,
                        ): Vec3FormulaArgs| {
                            let x = Vec3Pattern::from_parts(
                                x_kind.to_str()?.as_ref(),
                                x_a,
                                x_b,
                                x_period,
                            )?;
                            let y = Vec3Pattern::from_parts(
                                y_kind.to_str()?.as_ref(),
                                y_a,
                                y_b,
                                y_period,
                            )?;
                            let z = Vec3Pattern::from_parts(
                                z_kind.to_str()?.as_ref(),
                                z_a,
                                z_b,
                                z_period,
                            )?;
                            let name = name.to_str()?;
                            let field = resolve_batch_field(resolved, &name)?;
                            if field.path.is_some() || field.schema.ty != "vec3" {
                                return Err(runtime_error(format!(
                                    "批字段 {} 不是可批量写入的 vec3 根字段",
                                    name
                                )));
                            }
                            let formula = BatchVec3Formula {
                                axes: [x.axis(), y.axis(), z.axis()],
                            };
                            let mut writes = writes.borrow_mut();
                            if !writes.replace_fast_vec3_formula(&field, members, formula) {
                                for row in 0..members.len() {
                                    let entity = members[row];
                                    let value = formula.value(row);
                                    writes.fast_vec3_values[row] = value;
                                    writes.insert_vec3(row, entity, &field, value, members);
                                }
                            }
                            Ok(())
                        },
                    )?;
                    let row = self.factory.call::<Table>((get, set))?;
                    let selected = &selected;
                    let entity =
                        scope.create_function(move |_, (_batch, index): (Table, usize)| {
                            let entity = index
                                .checked_sub(1)
                                .and_then(|index| members.get(index))
                                .copied()
                                .ok_or_else(|| {
                                    runtime_error(format!("批行索引超出范围：{index}"))
                                })?;
                            selected.set(Some((index - 1, entity)));
                            Ok(row.clone())
                        })?;
                    let len = scope.create_function(|_, (): ()| Ok(self.members.len()))?;
                    let batch = self.factory.call::<Table>((
                        len,
                        entity,
                        set_vec3,
                        set_vec3_pattern,
                        set_vec3_formula,
                        true,
                    ))?;
                    self.update.call::<()>(batch)
                })
            },
        )?;
        let mut writes = writes.into_inner();
        self.fast_vec3_key = None;
        if let Some((key, values, formula)) = writes.take_fast_vec3() {
            self.fast_vec3_key = Some(key);
            self.fast_vec3_values = values;
            self.fast_vec3_formula = formula;
        }
        self.fast_values = writes.into_commands(members, commands);
        Ok(())
    }

    pub(super) fn has_fast_vec3(&self) -> bool {
        self.fast_vec3_key.is_some()
    }

    pub(super) fn fast_vec3_parts(&self) -> Option<Vec3BatchParts<'_>> {
        self.fast_vec3_key.map(|key| {
            (
                key,
                self.members.as_slice(),
                self.fast_vec3_values.as_slice(),
            )
        })
    }

    pub(super) fn fast_vec3_formula_parts(
        &self,
    ) -> Option<(Vec3BatchKey, &[EntityId], BatchVec3Formula)> {
        self.fast_vec3_formula.map(|formula| {
            (
                self.fast_vec3_key.expect("公式批写必须有字段键"),
                self.members.as_slice(),
                formula,
            )
        })
    }

    pub(super) fn clear_fast_vec3(&mut self) {
        self.fast_vec3_key = None;
        self.fast_vec3_formula = None;
        self.fast_vec3_values.clear();
    }

    pub(super) fn materialize_fast_vec3(&mut self, commands: &mut Vec<Command>) {
        let Some((component, field)) = self.fast_vec3_key else {
            return;
        };
        if let Some(formula) = self.fast_vec3_formula {
            for (row, value) in self.fast_vec3_values.iter_mut().enumerate() {
                *value = formula.value(row);
            }
        }
        for (entity, value) in self.members.iter().copied().zip(&self.fast_vec3_values) {
            commands.push(Command::SetField {
                entity,
                component,
                field: field.to_owned(),
                value: Value::Vec3(*value),
            });
        }
        self.clear_fast_vec3();
    }
}

/// 批量 vec3 的列模式。脚本把同一列的数值生成描述一次交给宿主，宿主按成员
/// 顺序直接填充列暂存，避免在 10k 行上创建 Lua 表和逐项跨边界调用。模式只
/// 生成数值，不改变成员集合、字段校验或事务提交语义。
#[derive(Clone, Copy)]
enum Vec3Pattern {
    Constant(f64),
    Linear { start: f64, step: f64 },
    Modulo { base: f64, step: f64, period: usize },
}

impl Vec3Pattern {
    fn from_parts(kind: &str, a: f64, b: f64, period: usize) -> mlua::Result<Self> {
        match kind {
            "constant" => Ok(Self::Constant(a)),
            "linear" => Ok(Self::Linear { start: a, step: b }),
            "modulo" if period > 0 => Ok(Self::Modulo {
                base: a,
                step: b,
                period,
            }),
            "modulo" => Err(runtime_error("批 vec3 formula 的 modulo period 必须大于零")),
            _ => Err(runtime_error(format!("批 vec3 formula 模式未知：{kind}"))),
        }
    }

    fn read(pattern: &Table, axis: &str) -> mlua::Result<Self> {
        let spec: Table = pattern
            .get(axis)
            .map_err(|_| runtime_error(format!("批 vec3 模式缺少 {axis} 列")))?;
        let kind: String = spec
            .get("kind")
            .map_err(|_| runtime_error(format!("批 vec3 {axis} 列缺少 kind")))?;
        match kind.as_str() {
            "constant" => Ok(Self::Constant(spec.get("value").map_err(|_| {
                runtime_error(format!("批 vec3 {axis} constant 缺少 value"))
            })?)),
            "linear" => Ok(Self::Linear {
                start: spec
                    .get("start")
                    .map_err(|_| runtime_error(format!("批 vec3 {axis} linear 缺少 start")))?,
                step: spec
                    .get("step")
                    .map_err(|_| runtime_error(format!("批 vec3 {axis} linear 缺少 step")))?,
            }),
            "modulo" => {
                let period: usize = spec
                    .get("period")
                    .map_err(|_| runtime_error(format!("批 vec3 {axis} modulo 缺少 period")))?;
                if period == 0 {
                    return Err(runtime_error(format!(
                        "批 vec3 {axis} modulo 的 period 必须大于零"
                    )));
                }
                Ok(Self::Modulo {
                    base: spec
                        .get("base")
                        .map_err(|_| runtime_error(format!("批 vec3 {axis} modulo 缺少 base")))?,
                    step: spec
                        .get("step")
                        .map_err(|_| runtime_error(format!("批 vec3 {axis} modulo 缺少 step")))?,
                    period,
                })
            }
            _ => Err(runtime_error(format!("批 vec3 {axis} 模式未知：{kind}"))),
        }
    }

    fn value(self, row: usize) -> f64 {
        match self {
            Self::Constant(value) => value,
            Self::Linear { start, step } => start + step * row as f64,
            Self::Modulo { base, step, period } => base + step * (row % period) as f64,
        }
    }

    fn axis(self) -> BatchVec3Axis {
        match self {
            Self::Constant(value) => BatchVec3Axis::Constant(value),
            Self::Linear { start, step } => BatchVec3Axis::Linear { start, step },
            Self::Modulo { base, step, period } => BatchVec3Axis::Modulo { base, step, period },
        }
    }
}

struct BatchField<'a> {
    component: ComponentId,
    root: &'a FieldSchema,
    schema: &'a FieldSchema,
    path: Option<FieldPath>,
}

fn resolve_batch_field(
    cache: &RefCell<HashMap<String, Rc<BatchField<'static>>>>,
    name: &str,
) -> mlua::Result<Rc<BatchField<'static>>> {
    if let Some(field) = cache.borrow().get(name).cloned() {
        return Ok(field);
    }
    let field = Rc::new(BatchField::resolve(name)?);
    cache
        .borrow_mut()
        .insert(name.to_owned(), Rc::clone(&field));
    Ok(field)
}

impl BatchField<'static> {
    fn resolve(name: &str) -> mlua::Result<Self> {
        static REGISTRY: LazyLock<Registry> = LazyLock::new(builtin_registry);
        for (separator, _) in name.rmatch_indices('.') {
            let (component, path) = name.split_at(separator);
            let Some(descriptor) = REGISTRY.by_name(component) else {
                continue;
            };
            let path = &path[1..];
            let root_name = path.split(['.', '[']).next().unwrap_or_default();
            let root = descriptor
                .fields
                .iter()
                .find(|field| field.name == root_name)
                .ok_or_else(|| runtime_error(format!("未知批字段：{name}")))?;
            let path = (path != root_name)
                .then(|| FieldPath::parse(path).map_err(runtime_error))
                .transpose()?;
            let schema = match &path {
                Some(path) => path.schema(root).map_err(runtime_error)?,
                None => root,
            };
            return Ok(Self {
                component: ComponentId(descriptor.id),
                root,
                schema,
                path,
            });
        }
        Err(runtime_error(format!("未知批字段：{name}")))
    }

    fn key(&self, entity: EntityId) -> (EntityId, ComponentId, &'static str) {
        (entity, self.component, &self.root.name)
    }

    fn read_root(&self, world: &World, entity: EntityId) -> mlua::Result<Value> {
        world
            .get_field(entity, self.component, &self.root.name)
            .ok_or_else(|| runtime_error(format!("实体 {entity} 缺少批字段 {}", self.root.name)))
    }

    fn to_lua(&self, lua: &mlua::Lua, root: &Value) -> mlua::Result<LuaValue> {
        match &self.path {
            Some(path) => path.read(root).map_or(Ok(LuaValue::Nil), |value| {
                lua_value::value_to_lua(lua, value)
            }),
            None => lua_value::value_to_lua(lua, root),
        }
    }
}

fn runtime_error(message: impl Into<String>) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

// 一次调用复用同一个行句柄，每次 entity(i) 改变当前行；脚本在本轮循环内使用它。
// scope 在回调返回后撤销借用，Lua 保存下来的句柄也不能再读写当前世界。
const BATCH_FACTORY: &str = r#"
    local function readonly()
        error('批句柄只读，请用 row:set() 写字段', 2)
    end
    return function(first, second, third, fourth, fifth, batch)
        local methods
        if batch then
            methods = {
                len = first,
                entity = second,
                set_vec3 = third,
                set_vec3_pattern = fourth,
                set_vec3_formula = fifth,
            }
        else
            methods = {get = first, set = second}
        end
        return setmetatable({}, {
            __metatable = false,
            __newindex = readonly,
            __index = methods,
        })
    end
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_root_field_uses_member_order_without_map_nodes() {
        let members = [EntityId::from_raw(4), EntityId::from_raw(8)];
        let field = BatchField::resolve("core.transform.position").unwrap();
        let mut writes = BatchWrites::new(members.len(), Vec::new(), Vec::new());
        writes.insert(
            0,
            members[0],
            &field,
            Value::Vec3([1.0, 2.0, 3.0]),
            &members,
        );
        writes.insert(
            1,
            members[1],
            &field,
            Value::Vec3([4.0, 5.0, 6.0]),
            &members,
        );
        let mut commands = Vec::new();
        let recycled = writes.into_commands(&members, &mut commands);
        assert!(recycled.capacity() >= members.len());
        assert_eq!(commands.len(), 2);
        assert!(matches!(
            &commands[0],
            Command::SetField { entity, value: Value::Vec3([1.0, 2.0, 3.0]), .. }
                if *entity == members[0]
        ));
        assert!(matches!(
            &commands[1],
            Command::SetField { entity, value: Value::Vec3([4.0, 5.0, 6.0]), .. }
                if *entity == members[1]
        ));
    }

    #[test]
    fn different_root_fields_promote_and_keep_deterministic_keys() {
        let members = [EntityId::from_raw(4)];
        let position = BatchField::resolve("core.transform.position").unwrap();
        let rotation = BatchField::resolve("core.transform.rotation").unwrap();
        let mut writes = BatchWrites::new(members.len(), Vec::new(), Vec::new());
        writes.insert(
            0,
            members[0],
            &position,
            Value::Vec3([1.0, 2.0, 3.0]),
            &members,
        );
        writes.insert(
            0,
            members[0],
            &rotation,
            Value::Quat([0.0, 0.0, 0.0, 1.0]),
            &members,
        );
        let mut commands = Vec::new();
        writes.into_commands(&members, &mut commands);
        assert_eq!(commands.len(), 2);
        let fields: Vec<_> = commands
            .iter()
            .map(|command| match command {
                Command::SetField { field, .. } => field.as_str(),
                _ => panic!("批写只能产出 SetField"),
            })
            .collect();
        assert_eq!(fields, ["position", "rotation"]);
    }
}
