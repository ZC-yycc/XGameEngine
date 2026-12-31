//! 插件作者值直接进入世界的 archetype 列，生命周期数据由上层宿主管理。

use std::{any::Any, sync::Arc};

use xgc_reflect::{ComponentSchema, Value};

use crate::Column;

pub(super) fn same_schema(left: &Arc<ComponentSchema>, right: &Arc<ComponentSchema>) -> bool {
    Arc::ptr_eq(left, right)
        || (left == right
            && left.fields.iter().zip(&right.fields).all(|(left, right)| {
                // PartialEq 忽略零的符号，但缺省行的哈希以及 schema 字节区分 ±0。
                left.default.as_f32().map(f32::to_bits) == right.default.as_f32().map(f32::to_bits)
                    && left.min.map(f64::to_bits) == right.min.map(f64::to_bits)
                    && left.max.map(f64::to_bits) == right.max.map(f64::to_bits)
            }))
}

#[derive(Clone)]
pub(super) struct F32Column {
    schema: Arc<ComponentSchema>,
    // 固定宽度，按声明顺序连续存储整行；所有偏移都受 values.len() = len × width 约束。
    // 零字段组件也有行，所以不能通过除以 width 推导行数。
    values: Vec<f32>,
    len: usize,
}

impl F32Column {
    pub(super) fn empty(schema: Arc<ComponentSchema>) -> Self {
        Self {
            schema,
            values: Vec::new(),
            len: 0,
        }
    }

    pub(super) fn new_row(
        schema: Arc<ComponentSchema>,
        fields: &[(String, Value)],
    ) -> Result<Self, String> {
        let mut column = Self::empty(schema);
        column.push_fields(fields)?;
        Ok(column)
    }

    fn slot(&self, name: &str) -> Option<usize> {
        self.schema
            .fields
            .iter()
            .position(|field| field.name == name)
    }

    fn checked_slot(&self, row: usize, name: &str, value: &Value) -> Result<(usize, f32), String> {
        if row >= self.len {
            return Err(format!("{} 行号越界：{row}", self.schema.name));
        }
        let slot = self
            .slot(name)
            .ok_or_else(|| format!("组件 {} 没有字段 {name}", self.schema.name))?;
        let value = self.schema.fields[slot]
            .decode_f32(value)
            .map_err(|message| format!("{}.{name}：{message}", self.schema.name))?;
        Ok((row * self.schema.fields.len() + slot, value))
    }
}

impl Column for F32Column {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn len(&self) -> usize {
        self.len
    }

    fn push_fields(&mut self, fields: &[(String, Value)]) -> Result<(), String> {
        let row = self.len;
        let offset = self.values.len();
        self.values.extend(
            self.schema
                .fields
                .iter()
                .map(|field| field.default.as_f32().expect("已校验的 f32 默认值")),
        );
        self.len += 1;
        for (field, value) in fields {
            if let Err(err) = self.set_field(row, field, value) {
                self.values.truncate(offset);
                self.len = row;
                return Err(err);
            }
        }
        Ok(())
    }

    fn swap_remove(&mut self, row: usize) {
        assert!(row < self.len, "f32 组件列删除的行号越界");
        let width = self.schema.fields.len();
        self.len -= 1;
        let last = self.len * width;
        if row < self.len {
            self.values.copy_within(last..last + width, row * width);
        }
        self.values.truncate(last);
    }

    fn get_field(&self, row: usize, field: &str) -> Option<Value> {
        if row >= self.len {
            return None;
        }
        let index = row * self.schema.fields.len() + self.slot(field)?;
        Some(Value::F64(f64::from(self.values[index])))
    }

    fn hash_field_into(&self, row: usize, field: &str, hash: &mut u64) {
        if let Some(value) = self.get_field(row, field) {
            value.hash_into(hash);
        }
    }

    fn set_field(&mut self, row: usize, field: &str, value: &Value) -> Result<(), String> {
        let (index, value) = self.checked_slot(row, field, value)?;
        self.values[index] = value;
        Ok(())
    }

    fn validate_field(&self, row: usize, field: &str, value: &Value) -> Result<(), String> {
        self.checked_slot(row, field, value).map(|_| ())
    }

    fn field_names(&self) -> Vec<&str> {
        self.schema
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect()
    }

    fn state_field_names(&self) -> Vec<&'static str> {
        Vec::new()
    }

    fn f32_schema(&self) -> Option<&Arc<ComponentSchema>> {
        Some(&self.schema)
    }

    fn clone_box(&self) -> Box<dyn Column> {
        Box::new(self.clone())
    }

    fn empty_like(&self) -> Box<dyn Column> {
        Box::new(Self::empty(Arc::clone(&self.schema)))
    }

    fn append_column(&mut self, source: &mut dyn Column) {
        let source = source
            .as_any_mut()
            .downcast_mut::<Self>()
            .expect("分区标量列类型已检查");
        debug_assert!(same_schema(&self.schema, &source.schema));
        self.len += std::mem::take(&mut source.len);
        self.values.append(&mut source.values);
    }

    fn push_from(&mut self, source: &dyn Column, row: usize) {
        let source = source
            .as_any()
            .downcast_ref::<Self>()
            .expect("f32 组件快照的列类型不一致");
        let width = self.schema.fields.len();
        debug_assert!(same_schema(&source.schema, &self.schema));
        debug_assert!(row < source.len);
        self.values
            .extend_from_slice(&source.values[row * width..(row + 1) * width]);
        self.len += 1;
    }
}
