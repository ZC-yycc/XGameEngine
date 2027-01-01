//! 每种控件共享一份属性描述。实例只存强类型属性，反射仅用于查询、编辑与调用。
use xgc_reflect::{
    FieldPath, FieldSchema, Method, MethodAccess, MethodSchema, ReflectValue, Value,
};

#[cfg(test)]
mod tests;

/// 名称是属性路径的根。类型由 Rust 绑定，登记无需组件编号或世界列。
pub struct ControlType<T: 'static> {
    schema: FieldSchema,
    methods: &'static [Method<T>],
    validator: fn(&T) -> Result<(), String>,
}

impl<T: ReflectValue + Default + 'static> ControlType<T> {
    pub fn register(name: &'static str, methods: &'static [Method<T>]) -> Result<Self, String> {
        if !FieldPath::parse(name).is_ok_and(|path| path.is_root()) {
            return Err("Expected a control name".into());
        }
        let schema = FieldSchema::from(T::descriptor(name, &T::default()));
        validate(&schema, &schema.default)?;
        Ok(Self {
            schema,
            methods,
            validator: |_| Ok(()),
        })
    }

    /// 字段范围无法表达最小值、当前值和最大值间的关系，由控件补充联合校验。
    pub fn with_validator(
        mut self,
        validator: fn(&T) -> Result<(), String>,
    ) -> Result<Self, String> {
        validator(&T::default())?;
        self.validator = validator;
        Ok(self)
    }

    pub(crate) fn validate_instance(&self, target: &T) -> Result<(), String> {
        validate(&self.schema, &target.to_value())?;
        (self.validator)(target)
    }

    pub fn schema(&self) -> &FieldSchema {
        &self.schema
    }

    pub fn methods(&self) -> impl Iterator<Item = &MethodSchema> {
        self.methods
            .iter()
            .map(|m| &m.schema)
            .filter(|s| s.allows(MethodAccess::Editor))
    }

    fn check_root(&self, path: &FieldPath) -> Result<(), String> {
        if path.root() != self.schema.name {
            return Err("Path belongs to a different control type".into());
        }
        Ok(())
    }

    pub fn read(&self, target: &T, path: &FieldPath) -> Result<Value, String> {
        self.check_root(path)?;
        path.schema(&self.schema)
            .map_err(|_| "Unknown control property")?;
        path.read(&target.to_value())
            .cloned()
            .map_err(|_| "Property is not available".into())
    }

    /// 校验后才提交。按实际存储精度判断变化，重复写入不触发更新。
    pub fn write(&self, target: &mut T, path: &FieldPath, value: Value) -> Result<bool, String> {
        self.check_root(path)?;
        let field = path
            .writable_schema(&self.schema)
            .map_err(|_| "Property is not writable")?;
        validate(field, &value)?;
        let mut projected = target.to_value();
        let old = path
            .replace(&mut projected, value)
            .map_err(|_| "Property is not available")?;
        let next = T::from_value(&projected).map_err(|_| "Invalid control properties")?;
        (self.validator)(&next)?;
        if path
            .read(&next.to_value())
            .map_err(|_| "Property is not available")?
            == &old
        {
            return Ok(false);
        }
        *target = next;
        Ok(true)
    }

    /// 只开放 Editor 方法。返回值和全部副作用通过检查后一次提交。
    pub fn invoke(
        &self,
        target: &mut T,
        name: &str,
        args: &[Value],
    ) -> Result<(Option<Value>, bool), String> {
        let method = self
            .methods
            .iter()
            .find(|m| m.schema.name == name && m.schema.allows(MethodAccess::Editor))
            .ok_or("Unknown control method")?;
        for (param, arg) in method.schema.parameters.iter().zip(args) {
            validate(param, arg)?;
        }
        let before = target.to_value();
        let mut copy = T::from_value(&before).map_err(|_| "Invalid control properties")?;
        let result = method
            .evaluate(&mut copy, MethodAccess::Editor, args)
            .map_err(|_| format!("Control method {name} failed"))?;
        if let (Some(field), Some(value)) = (&method.schema.returns, &result) {
            check_ranges(field, value)?;
        }
        let after = copy.to_value();
        if before == after {
            return Ok((result, false));
        }
        if !method.schema.mutable {
            return Err("A query changed control properties".into());
        }
        validate(&self.schema, &after)?;
        (self.validator)(&copy)?;
        check_writes(&self.schema, &self.schema.name, &before, &after)?;
        *target = copy;
        Ok((result, true))
    }
}

// 结构体允许只改一个可写成员。容器换形或枚举切换分支时须能替换整个目标。
fn check_writes(root: &FieldSchema, path: &str, old: &Value, new: &Value) -> Result<(), String> {
    if old == new {
        return Ok(());
    }
    match (old, new) {
        (Value::Struct(a), Value::Struct(b)) if a.keys().eq(b.keys()) => {
            for (key, v) in b {
                check_writes(root, &format!("{path}.{key}"), &a[key], v)?;
            }
        }
        (Value::List(a), Value::List(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                check_writes(root, &format!("{path}[{i}]"), x, y)?;
            }
        }
        (Value::Map(a), Value::Map(b)) if a.keys().eq(b.keys()) => {
            for (key, v) in b {
                check_writes(
                    root,
                    &format!("{path}{}", FieldPath::key_segment(key)),
                    &a[key],
                    v,
                )?;
            }
        }
        (
            Value::Enum {
                variant: a,
                payload: x,
            },
            Value::Enum {
                variant: b,
                payload: y,
            },
        ) if a == b => {
            check_writes(root, &format!("{path}.{a}"), x, y)?;
        }
        _ => {
            FieldPath::parse(path)
                .and_then(|p| p.writable_schema(root))
                .map_err(|_| format!("Method cannot write {path}"))?;
        }
    }
    Ok(())
}

fn validate(schema: &FieldSchema, value: &Value) -> Result<(), String> {
    if !schema.fits(value) || !value.is_finite() {
        return Err(format!("Invalid value for {}", schema.name));
    }
    check_ranges(schema, value)
}

// fits 只检查结构。整体写入时也要检查每一层的范围，避免经容器绕过叶字段。
fn check_ranges(schema: &FieldSchema, value: &Value) -> Result<(), String> {
    let invalid = || format!("Value outside the range of {}", schema.name);
    let bounded = |n: f64| {
        if schema.min.is_some_and(|min| n < min) || schema.max.is_some_and(|max| n > max) {
            return Err(invalid());
        }
        Ok(())
    };
    match value {
        Value::F64(_) if schema.ty == "f32" => {
            schema.decode_f32(value).map(|_| ()).map_err(|_| invalid())
        }
        Value::F64(n) => bounded(*n),
        Value::I64(n) => {
            // 整数原值不经过浮点，避免在 2^53 以上丢失低位。
            let n = i128::from(*n);
            if schema.min.is_some_and(|min| n < min.ceil() as i128)
                || schema.max.is_some_and(|max| n > max.floor() as i128)
            {
                return Err(invalid());
            }
            Ok(())
        }
        Value::Vec2(v) => v.iter().copied().try_for_each(bounded),
        Value::Vec3(v) => v.iter().copied().try_for_each(bounded),
        Value::Vec4(v) | Value::Quat(v) => v.iter().copied().try_for_each(bounded),
        Value::Struct(fields) => schema
            .fields
            .iter()
            .try_for_each(|f| check_ranges(f, &fields[&f.name])),
        Value::List(items) => items
            .iter()
            .try_for_each(|v| check_ranges(schema.element.as_deref().ok_or_else(invalid)?, v)),
        Value::Map(items) => items
            .values()
            .try_for_each(|v| check_ranges(schema.element.as_deref().ok_or_else(invalid)?, v)),
        Value::Enum { variant, payload } => {
            check_ranges(schema.variant(variant).ok_or_else(invalid)?, payload)
        }
        _ => Ok(()),
    }
}
