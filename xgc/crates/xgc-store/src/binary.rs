//! 二进制 cooked 世界：`XGCB` 固定小端格式，省掉 JSON 解析。

use std::collections::{btree_map::Entry, BTreeMap};
use std::path::Path;

use xgc_base::EntityId;
use xgc_world::{
    ComponentData, ComponentId, EntityData, LightKind, SceneEnvironment, SceneLight, Value, World,
    WorldData,
};

use crate::{write_atomic, Result, StoreError};

const MAGIC: &[u8; 4] = b"XGCB";
/// 8：配合世界移除惰性 Rust 附件，旧包由项目重新生成。
const VERSION: u32 = 8;
const MAP_TAG: u8 = 11;
const ENUM_TAG: u8 = 12;
// 读写共用限制，防止深层反射值耗尽线程栈。
const MAX_VALUE_DEPTH: usize = 64;

pub fn encode_world(data: &WorldData) -> std::result::Result<Vec<u8>, String> {
    let mut writer = Writer::default();
    writer.bytes.extend_from_slice(MAGIC);
    writer.u32(VERSION);
    writer.u64(data.revision);
    writer.u64(data.next_id);
    write_environment(&mut writer, &data.environment)?;
    writer.length(data.entities.len())?;
    for entity in &data.entities {
        entity.id.validate().map_err(|error| error.to_string())?;
        writer.u64(entity.id.raw());
        writer.u64(entity.revision);
        writer.length(entity.components.len())?;
        for component in &entity.components {
            writer.u32(component.component.0);
            writer.length(component.fields.len())?;
            for (name, value) in &component.fields {
                writer.string(name)?;
                writer.value(value, MAX_VALUE_DEPTH)?;
            }
        }
    }
    Ok(writer.bytes)
}

pub fn decode_world(bytes: &[u8]) -> std::result::Result<WorldData, String> {
    let (reader, header, count) = Reader::open(bytes)?;
    let mut entities = Vec::with_capacity(count);
    reader.rows(count, |row| {
        entities.push(std::mem::replace(
            row,
            EntityData::new(EntityId::from_raw(0)),
        ));
        Ok(())
    })?;
    Ok(header.with_entities(entities))
}

/// 播放器与文档读取共用同一份格式判定，只有需要交回文档时才转移每一行的所有权。
pub fn restore_world_binary(world: &mut World, bytes: &[u8]) -> std::result::Result<(), String> {
    let (reader, header, count) = Reader::open(bytes)?;
    world.restore_world_from(
        count,
        |push| {
            reader.rows(count, |row| push(row))?;
            Ok(header)
        },
        |_| {},
    )
}

fn write_environment(
    writer: &mut Writer,
    environment: &SceneEnvironment,
) -> std::result::Result<(), String> {
    for value in environment.ambient {
        writer.f64(f64::from(value));
    }
    writer.length(environment.lights.len())?;
    for light in &environment.lights {
        writer.string(&light.name)?;
        writer.u8(match light.kind {
            LightKind::Directional => 0,
            LightKind::Point => 1,
        });
        for value in light.direction {
            writer.f64(f64::from(value));
        }
        for value in light.position {
            writer.f64(f64::from(value));
        }
        for value in light.color {
            writer.f64(f64::from(value));
        }
        writer.f64(f64::from(light.intensity));
        writer.f64(f64::from(light.range));
        writer.u8(u8::from(light.casts_shadow));
        writer.u32(light.shadow_resolution);
    }
    Ok(())
}

fn read_environment(reader: &mut Reader<'_>) -> std::result::Result<SceneEnvironment, String> {
    let ambient = [
        reader.f64()? as f32,
        reader.f64()? as f32,
        reader.f64()? as f32,
    ];
    let light_count = reader.count(4 + 1 + 11 * 8 + 1 + 4)?;
    let mut lights = Vec::with_capacity(light_count);
    for _ in 0..light_count {
        let name = reader.string()?;
        let kind = match reader.u8()? {
            0 => LightKind::Directional,
            1 => LightKind::Point,
            other => return Err(format!("XGCB 未知光源类型：{other}")),
        };
        let direction = [
            reader.f64()? as f32,
            reader.f64()? as f32,
            reader.f64()? as f32,
        ];
        let position = [
            reader.f64()? as f32,
            reader.f64()? as f32,
            reader.f64()? as f32,
        ];
        let color = [
            reader.f64()? as f32,
            reader.f64()? as f32,
            reader.f64()? as f32,
        ];
        let intensity = reader.f64()? as f32;
        let range = reader.f64()? as f32;
        let casts_shadow = reader.u8()? != 0;
        let shadow_resolution = reader.u32()?;
        lights.push(SceneLight {
            name,
            kind,
            direction,
            position,
            color,
            intensity,
            range,
            casts_shadow,
            shadow_resolution,
        });
    }
    Ok(SceneEnvironment { lights, ambient })
}

pub fn save_world_binary(path: &Path, data: &WorldData) -> Result<()> {
    let bytes = encode_world(data).map_err(StoreError::Format)?;
    write_atomic(path, &bytes)
}

pub fn load_world_binary(path: &Path) -> Result<WorldData> {
    let bytes = std::fs::read(path)?;
    decode_world(&bytes).map_err(StoreError::Format)
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn bytes(&mut self, value: &[u8]) {
        self.bytes.extend_from_slice(value);
    }

    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }

    fn f64(&mut self, value: f64) {
        self.u64(value.to_bits());
    }

    fn length(&mut self, length: usize) -> std::result::Result<(), String> {
        self.u32(u32::try_from(length).map_err(|_| "XGCB 长度溢出".to_string())?);
        Ok(())
    }

    fn string(&mut self, value: &str) -> std::result::Result<(), String> {
        self.length(value.len())?;
        self.bytes(value.as_bytes());
        Ok(())
    }

    fn keyed_values(
        &mut self,
        values: &BTreeMap<String, Value>,
        levels: usize,
    ) -> std::result::Result<(), String> {
        self.length(values.len())?;
        for (name, value) in values {
            self.string(name)?;
            self.value(value, levels)?;
        }
        Ok(())
    }

    fn value(&mut self, value: &Value, levels: usize) -> std::result::Result<(), String> {
        if levels == 0 {
            return Err(format!("XGCB 值嵌套超过 {MAX_VALUE_DEPTH} 层"));
        }
        match value {
            Value::Bool(value) => {
                self.u8(0);
                self.u8(u8::from(*value));
            }
            Value::I64(value) => {
                self.u8(1);
                self.u64(*value as u64);
            }
            Value::F64(value) => {
                self.u8(2);
                self.f64(*value);
            }
            Value::String(value) => {
                self.u8(3);
                self.string(value)?;
            }
            Value::Vec2(value) => {
                self.u8(4);
                self.f64(value[0]);
                self.f64(value[1]);
            }
            Value::Vec3(value) => {
                self.u8(5);
                for value in value {
                    self.f64(*value);
                }
            }
            Value::Vec4(value) => {
                self.u8(6);
                for value in value {
                    self.f64(*value);
                }
            }
            Value::Quat(value) => {
                self.u8(7);
                for value in value {
                    self.f64(*value);
                }
            }
            Value::Entity(value) => {
                self.u8(8);
                self.u64(*value);
            }
            Value::List(values) => {
                self.u8(9);
                self.length(values.len())?;
                for value in values {
                    self.value(value, levels - 1)?;
                }
            }
            Value::Struct(fields) => {
                self.u8(10);
                self.keyed_values(fields, levels - 1)?;
            }
            Value::Map(entries) => {
                self.u8(MAP_TAG);
                self.keyed_values(entries, levels - 1)?;
            }
            Value::Enum { variant, payload } => {
                self.u8(ENUM_TAG);
                self.string(variant)?;
                self.value(payload, levels - 1)?;
            }
        }
        Ok(())
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> Reader<'a> {
    fn open(bytes: &'a [u8]) -> std::result::Result<(Self, WorldData<()>, usize), String> {
        let mut reader = Self { bytes, cursor: 0 };
        if reader.take(4)? != MAGIC {
            return Err("magic 不是 XGCB".to_string());
        }
        let version = reader.u32()?;
        if version != VERSION {
            return Err(format!("不支持的 XGCB 版本：{version}"));
        }
        let revision = reader.u64()?;
        let next_id = reader.u64()?;
        let environment = read_environment(&mut reader)?;
        let entity_count = reader.count(8 + 8 + 4)?;
        Ok((
            reader,
            WorldData {
                revision,
                next_id,
                entities: (),
                environment,
            },
            entity_count,
        ))
    }

    fn rows(
        mut self,
        count: usize,
        mut push: impl FnMut(&mut EntityData) -> std::result::Result<(), String>,
    ) -> std::result::Result<(), String> {
        let mut row = EntityData::new(EntityId::from_raw(0));
        for _ in 0..count {
            row.id = EntityId::from_raw(self.u64()?);
            row.id.validate().map_err(|error| error.to_string())?;
            row.revision = self.u64()?;
            let components = self.count(4 + 4)?;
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
                    let tag = self.u8()?;
                    if let (3, Value::String(text)) = (tag, &mut *value) {
                        self.read_string(text)?;
                    } else {
                        *value = self.tagged_value(tag, MAX_VALUE_DEPTH)?;
                    }
                }
            }
            push(&mut row)?;
        }
        if self.cursor != self.bytes.len() {
            return Err(format!(
                "XGCB 尾部有 {} 字节多余数据",
                self.bytes.len() - self.cursor
            ));
        }
        Ok(())
    }

    fn take(&mut self, length: usize) -> std::result::Result<&'a [u8], String> {
        let end = self
            .cursor
            .checked_add(length)
            .ok_or_else(|| "XGCB 长度溢出".to_string())?;
        if end > self.bytes.len() {
            return Err("XGCB 数据被截断".to_string());
        }
        let slice = &self.bytes[self.cursor..end];
        self.cursor = end;
        Ok(slice)
    }

    fn u8(&mut self) -> std::result::Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> std::result::Result<u32, String> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes(bytes.try_into().expect("4 字节")))
    }

    fn u64(&mut self) -> std::result::Result<u64, String> {
        let bytes = self.take(8)?;
        Ok(u64::from_le_bytes(bytes.try_into().expect("8 字节")))
    }

    fn f64(&mut self) -> std::result::Result<f64, String> {
        Ok(f64::from_bits(self.u64()?))
    }

    fn string(&mut self) -> std::result::Result<String, String> {
        let mut text = String::new();
        self.read_string(&mut text)?;
        Ok(text)
    }

    fn read_string(&mut self, text: &mut String) -> std::result::Result<(), String> {
        let length = self.u32()? as usize;
        let bytes = self.take(length)?;
        if text.as_bytes() != bytes {
            let decoded = std::str::from_utf8(bytes)
                .map_err(|err| format!("XGCB 字符串不是 UTF-8：{err}"))?;
            text.clear();
            text.push_str(decoded);
        }
        Ok(())
    }

    fn count(&mut self, min_entry_size: usize) -> std::result::Result<usize, String> {
        let count = self.u32()? as usize;
        // 在分配前确认剩余数据至少能容纳声明的条目数。
        if count > (self.bytes.len() - self.cursor) / min_entry_size {
            return Err("XGCB 条目数量超过剩余数据长度".to_string());
        }
        Ok(count)
    }

    fn keyed_values(
        &mut self,
        levels: usize,
        key_kind: &str,
    ) -> std::result::Result<BTreeMap<String, Value>, String> {
        let count = self.count(4 + 2)?;
        let mut values = BTreeMap::new();
        for _ in 0..count {
            let key = self.string()?;
            match values.entry(key) {
                Entry::Vacant(entry) => {
                    entry.insert(self.value(levels)?);
                }
                Entry::Occupied(entry) => {
                    return Err(format!("XGCB {key_kind}重复：{}", entry.key()));
                }
            }
        }
        Ok(values)
    }

    fn value(&mut self, levels: usize) -> std::result::Result<Value, String> {
        if levels == 0 {
            return Err(format!("XGCB 值嵌套超过 {MAX_VALUE_DEPTH} 层"));
        }
        let tag = self.u8()?;
        self.tagged_value(tag, levels)
    }

    fn tagged_value(&mut self, tag: u8, levels: usize) -> std::result::Result<Value, String> {
        Ok(match tag {
            0 => Value::Bool(self.u8()? != 0),
            1 => Value::I64(self.u64()? as i64),
            2 => Value::F64(self.f64()?),
            3 => Value::String(self.string()?),
            4 => Value::Vec2([self.f64()?, self.f64()?]),
            5 => Value::Vec3([self.f64()?, self.f64()?, self.f64()?]),
            6 => Value::Vec4([self.f64()?, self.f64()?, self.f64()?, self.f64()?]),
            7 => Value::Quat([self.f64()?, self.f64()?, self.f64()?, self.f64()?]),
            8 => Value::Entity(self.u64()?),
            9 => {
                let count = self.count(2)?;
                let mut values = Vec::new();
                for _ in 0..count {
                    values.push(self.value(levels - 1)?);
                }
                Value::List(values)
            }
            10 => Value::Struct(self.keyed_values(levels - 1, "结构字段")?),
            MAP_TAG => Value::Map(self.keyed_values(levels - 1, "映射键")?),
            ENUM_TAG => Value::Enum {
                variant: self.string()?,
                payload: Box::new(self.value(levels - 1)?),
            },
            tag => return Err(format!("XGCB 未知值标签：{tag}")),
        })
    }
}
