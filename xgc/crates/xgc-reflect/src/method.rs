//! 可调用项只描述纯组件运算。调用者在副本上求值，写回经过原有的字段事务。
use crate::{FieldSchema, Value};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MethodAccess {
    Rust,
    Script,
    Editor,
    Agent,
    Event,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MethodSchema {
    pub name: String,
    pub summary: String,
    pub mutable: bool,
    pub parameters: Vec<FieldSchema>,
    pub returns: Option<FieldSchema>,
    pub access: Vec<MethodAccess>,
}

impl MethodSchema {
    pub fn allows(&self, source: MethodAccess) -> bool {
        source == MethodAccess::Rust || self.access.contains(&source)
    }

    pub fn check(&self, source: MethodAccess, args: &[Value]) -> Result<(), String> {
        if !self.allows(source) {
            return Err(format!("{} is unavailable to {source:?}", self.name));
        }
        if self.parameters.len() != args.len() {
            return Err(format!(
                "{} expects {} arguments, received {}",
                self.name,
                self.parameters.len(),
                args.len()
            ));
        }
        for (param, value) in self.parameters.iter().zip(args) {
            if !param.fits(value) || !value.is_finite() {
                return Err(format!(
                    "{} requires {} ({})",
                    self.name, param.name, param.ty
                ));
            }
        }
        Ok(())
    }
}

type Handler<T> = fn(&mut T, &[Value]) -> Result<Option<Value>, String>;

pub struct Method<T> {
    pub schema: MethodSchema,
    handler: Handler<T>,
}

impl<T> Method<T> {
    pub fn new(schema: MethodSchema, handler: Handler<T>) -> Self {
        Self { schema, handler }
    }

    pub fn evaluate(
        &self,
        receiver: &mut T,
        source: MethodAccess,
        args: &[Value],
    ) -> Result<Option<Value>, String> {
        self.schema.check(source, args)?;
        let result = (self.handler)(receiver, args)?;
        match (&self.schema.returns, &result) {
            (Some(ty), Some(value)) if ty.fits(value) && value.is_finite() => Ok(result),
            (None, None) => Ok(None),
            _ => Err(format!("Invalid return value from {}", self.schema.name)),
        }
    }
}

impl Value {
    /// JSON 无法往返 NaN 和无穷值，结果以及嵌套字段写回前都必须检查。
    pub fn is_finite(&self) -> bool {
        match self {
            Self::F64(v) => v.is_finite(),
            Self::Vec2(v) => v.iter().all(|x| x.is_finite()),
            Self::Vec3(v) => v.iter().all(|x| x.is_finite()),
            Self::Vec4(v) | Self::Quat(v) => v.iter().all(|x| x.is_finite()),
            Self::List(v) => v.iter().all(Self::is_finite),
            Self::Struct(v) | Self::Map(v) => v.values().all(Self::is_finite),
            Self::Enum { payload, .. } => payload.is_finite(),
            _ => true,
        }
    }
}
