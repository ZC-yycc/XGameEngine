//! 每 32 行以完整布局重新开始。即使输入刻意重复一个大字段，展开倍数也受块长限制。
//! ID 和修订号总是独立写入。组件数最高位表示沿用上一行布局，低 31 位按原字段顺序标记改动。
use super::{
    ComponentData, ComponentId, EntityData, EntityId, Reader, Value, Writer, MAX_VALUE_DEPTH,
};

const BLOCK: usize = 32;
const DELTA: u32 = 1 << 31;
const MAX_FIELDS: usize = 31;

fn unchanged(a: &Value, b: &Value) -> bool {
    // 相等的浮点数仍可能有不同的符号位。嵌套值始终走完整写入，以免跳过深度检查。
    match (a, b) {
        (Value::F64(x), Value::F64(y)) => x.to_bits() == y.to_bits(),
        (Value::Vec2(x), Value::Vec2(y)) => x.map(f64::to_bits) == y.map(f64::to_bits),
        (Value::Vec3(x), Value::Vec3(y)) => x.map(f64::to_bits) == y.map(f64::to_bits),
        (Value::Vec4(x), Value::Vec4(y)) | (Value::Quat(x), Value::Quat(y)) => {
            x.map(f64::to_bits) == y.map(f64::to_bits)
        }
        (Value::String(_) | Value::Entity(_) | Value::Bool(_) | Value::I64(_), _) => a == b,
        _ => false,
    }
}

fn changes(previous: &[ComponentData], current: &[ComponentData]) -> Option<u32> {
    if current.len() != previous.len() || current.is_empty() || current.len() > MAX_FIELDS {
        return None;
    }
    let mut mask = 0;
    let mut n = 0;
    for (a, b) in previous.iter().zip(current) {
        if a.component != b.component
            || a.fields.len() != b.fields.len()
            || b.fields.len() > MAX_FIELDS - n
        {
            return None;
        }
        for ((name, old), (other, value)) in a.fields.iter().zip(&b.fields) {
            if name != other {
                return None;
            }
            if !unchanged(old, value) {
                mask |= 1 << n;
            }
            n += 1;
        }
    }
    Some(mask)
}

impl Writer {
    pub(super) fn rows(&mut self, entities: &[EntityData]) -> Result<(), String> {
        for (i, entity) in entities.iter().enumerate() {
            entity.id.validate().map_err(|error| error.to_string())?;
            self.u64(entity.id.raw());
            self.u64(entity.revision);
            if i % BLOCK != 0 {
                if let Some(mut mask) = changes(&entities[i - 1].components, &entity.components) {
                    self.u32(DELTA | mask);
                    for (_, value) in entity.components.iter().flat_map(|c| &c.fields) {
                        if mask & 1 != 0 {
                            self.value(value, MAX_VALUE_DEPTH)?;
                        }
                        mask >>= 1;
                    }
                    continue;
                }
            }
            if entity.components.len() >= DELTA as usize {
                return Err("XGCB 组件数溢出".into());
            }
            self.length(entity.components.len())?;
            for component in &entity.components {
                self.u32(component.component.0);
                self.length(component.fields.len())?;
                for (name, value) in &component.fields {
                    self.string(name)?;
                    self.value(value, MAX_VALUE_DEPTH)?;
                }
            }
        }
        Ok(())
    }
}

impl Reader<'_> {
    pub(super) fn rows(
        mut self,
        count: usize,
        mut push: impl FnMut(&EntityData) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut row = EntityData::new(EntityId::from_raw(0));
        for i in 0..count {
            row.id = EntityId::from_raw(self.u64()?);
            row.id.validate().map_err(|error| error.to_string())?;
            row.revision = self.u64()?;
            let code = self.u32()?;
            if code & DELTA == 0 {
                let components = self.check_count(code as usize, 8)?;
                row.components.resize_with(components, || ComponentData {
                    component: ComponentId(0),
                    fields: Vec::new(),
                });
                for component in &mut row.components {
                    component.component = ComponentId(self.u32()?);
                    let fields = self.count(4 + 2)?;
                    component
                        .fields
                        .resize_with(fields, || (String::new(), Value::Bool(false)));
                    for (name, value) in &mut component.fields {
                        self.read_string(name)?;
                        self.read_field(value)?;
                    }
                }
            } else {
                if i % BLOCK == 0 || row.components.is_empty() || row.components.len() > MAX_FIELDS
                {
                    return Err("XGCB 缺少可继承的前一行布局".into());
                }
                let mut mask = code & !DELTA;
                let mut n = 0;
                for component in &mut row.components {
                    n += component.fields.len();
                    if n > MAX_FIELDS {
                        return Err("XGCB 继承布局超过 31 个字段".into());
                    }
                    for (_, value) in &mut component.fields {
                        if mask & 1 != 0 {
                            self.read_field(value)?;
                        }
                        mask >>= 1;
                    }
                }
                if mask != 0 {
                    return Err("XGCB 变更位超出字段范围".into());
                }
            }
            push(&row)?;
        }
        if self.cursor != self.bytes.len() {
            return Err(format!(
                "XGCB 尾部有 {} 字节多余数据",
                self.bytes.len() - self.cursor
            ));
        }
        Ok(())
    }

    fn read_field(&mut self, value: &mut Value) -> Result<(), String> {
        let tag = self.u8()?;
        if let (3, Value::String(text)) = (tag, &mut *value) {
            self.read_string(text)?;
        } else {
            *value = self.tagged_value(tag, MAX_VALUE_DEPTH)?;
        }
        Ok(())
    }
}
