//! 由注册表提供嵌套结构与非零默认值，交互和无窗口测试使用相同的数据。
use crate::EditorState;
use std::collections::BTreeMap;
use xgc_base::EntityId;
use xgc_reflect::{Component, ComponentId, FieldDescriptor, FieldType, Value};
use xgc_world::World;

pub(crate) fn fixture() -> (EditorState, EntityId) {
    let mut world = World::new();
    world.register_component::<Containers>();
    let key = world.spawn((Containers::default_value(),));
    let entity = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(entity));
    (state, entity)
}

pub(crate) const ESCAPED_KEY: &str = "a.\"b\\c]";

#[derive(Clone)]
pub(crate) struct Containers {
    entries: Value,
    pub(crate) mode: Value,
}

impl Component for Containers {
    const ID: ComponentId = ComponentId(0xffff);
    const NAME: &'static str = "test.containers";

    fn default_value() -> Self {
        Self {
            entries: Value::Map(BTreeMap::from([(ESCAPED_KEY.to_string(), weight(4.55))])),
            mode: mode("Disabled", Value::Struct(BTreeMap::new())),
        }
    }

    fn fields() -> Vec<FieldDescriptor> {
        let weight_field = FieldDescriptor::new("weight", FieldType::F64, Value::F64(0.25));
        let entry =
            FieldDescriptor::new("entry", FieldType::Struct(vec![weight_field]), weight(0.25));
        let disabled = FieldDescriptor::new(
            "Disabled",
            FieldType::Struct(vec![]),
            Value::Struct(BTreeMap::new()),
        );
        let threshold = FieldDescriptor::new("threshold", FieldType::F64, Value::F64(0.75));
        let tuned = FieldDescriptor::new("Tuned", FieldType::Struct(vec![threshold]), tuning(0.75));
        let default = Self::default_value();
        vec![
            FieldDescriptor::new("entries", FieldType::Map(Box::new(entry)), default.entries),
            FieldDescriptor::new("mode", FieldType::Enum(vec![disabled, tuned]), default.mode),
        ]
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        match field {
            "entries" => Some(self.entries.clone()),
            "mode" => Some(self.mode.clone()),
            _ => None,
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match (field, value) {
            ("entries", Value::Map(_)) => self.entries = value.clone(),
            ("mode", Value::Enum { .. }) => self.mode = value.clone(),
            _ => return Err(format!("无效的测试字段：{field}")),
        }
        Ok(())
    }
}

pub(crate) fn weight(value: f64) -> Value {
    Value::Struct(BTreeMap::from([("weight".into(), Value::F64(value))]))
}

pub(crate) fn tuning(value: f64) -> Value {
    Value::Struct(BTreeMap::from([("threshold".into(), Value::F64(value))]))
}

pub(crate) fn mode(variant: &str, payload: Value) -> Value {
    Value::Enum {
        variant: variant.to_string(),
        payload: Box::new(payload),
    }
}
