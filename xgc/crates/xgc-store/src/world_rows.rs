//! 用与编辑文档相同的包络和派生字段校验读取原生世界，只替换实体数组的接收方。

use std::fmt;
use std::io::{self, Write};

use serde::de::{DeserializeSeed, Error, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use xgc_base::EntityId;
use xgc_world::{EntityData, World, WorldData};

use crate::{checked_payload, Envelope};

/// 字段顺序不受限制，包括实体数组出现在版本和环境之前。完整文件校验失败不提交任何列。
pub fn restore_world_json(world: &mut World, text: &str) -> Result<(), String> {
    world.restore_world_from(
        0,
        |push| {
            let mut envelope = Envelope {
                format_version: 0,
                kind: String::new(),
                payload: WorldData::default().with_entities(Rows(push)),
            };
            let mut decoder = serde_json::Deserializer::from_str(text);
            let decoded = Deserialize::deserialize_in_place(&mut decoder, &mut envelope)
                .and_then(|()| decoder.end())
                .map(|()| envelope);
            let data = checked_payload(text.as_bytes(), "world", decoded)
                .map_err(|err| err.to_string())?;
            Ok(data.with_entities(()))
        },
        |_| {},
    )
}

struct Rows<'a>(&'a mut dyn FnMut(&EntityData) -> Result<(), String>);

impl<'de> Deserialize<'de> for Rows<'_> {
    fn deserialize<D: Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        // 行接收方由世界提供，反序列化器不能自行创建或替换。
        Err(D::Error::custom("缺少世界实体接收方"))
    }

    fn deserialize_in_place<D: Deserializer<'de>>(de: D, place: &mut Self) -> Result<(), D::Error> {
        de.deserialize_seq(place)
    }
}

impl<'de> Visitor<'de> for &mut Rows<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("实体数组")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let mut row = EntityData::new(EntityId::from_raw(0));
        while seq.next_element_seed(Row(&mut row))?.is_some() {
            (self.0)(&row).map_err(A::Error::custom)?;
        }
        Ok(())
    }
}

struct Row<'a>(&'a mut EntityData);

impl<'de> DeserializeSeed<'de> for Row<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        EntityData::deserialize_in_place(de, self.0)
    }
}

/// 保留包络、世界字段和各实体的行边界。实体内部的多层字段缩进占大世界原文约七成。
/// 格式器只接触 JSON 结构，数值精度、字符串转义和字段顺序都由原序列化器负责。
#[derive(Default)]
pub(super) struct WorldFormatter {
    depth: usize,
}

impl WorldFormatter {
    fn separator<W: Write + ?Sized>(&self, writer: &mut W, first: bool) -> io::Result<()> {
        if !first {
            writer.write_all(b",")?;
        }
        if self.depth <= 3 {
            writer.write_all(&b"\n      "[..1 + 2 * self.depth])?;
        }
        Ok(())
    }
}

impl serde_json::ser::Formatter for WorldFormatter {
    fn begin_array<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        self.depth += 1;
        writer.write_all(b"[")
    }

    fn end_array<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        self.depth -= 1;
        if self.depth == 2 {
            self.separator(writer, true)?;
        }
        writer.write_all(b"]")
    }

    fn begin_array_value<W: Write + ?Sized>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.separator(writer, first)
    }

    fn begin_object<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        self.depth += 1;
        writer.write_all(b"{")
    }

    fn end_object<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        self.depth -= 1;
        if self.depth <= 2 {
            self.separator(writer, true)?;
        }
        writer.write_all(b"}")
    }

    fn begin_object_key<W: Write + ?Sized>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.separator(writer, first)
    }

    fn begin_object_value<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(if self.depth <= 3 { b": " } else { b":" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgc_world::Transform;

    #[test]
    fn saved_world_keeps_one_entity_per_line_without_reformatting_literals() {
        let mut world = World::new();
        for value in ["换行\n  空格", "带括号 }, {", ""] {
            world.spawn((
                Transform::default(),
                xgc_world::Name {
                    value: value.into(),
                },
            ));
        }
        let data = world.world_data();
        let bytes = crate::checked_document_bytes("world", &data).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        let lines: Vec<_> = text
            .lines()
            .filter(|line| line.contains(r#""id":"#))
            .collect();
        assert_eq!(lines.len(), data.entities.len());
        for (line, entity) in lines.into_iter().zip(&data.entities) {
            assert_eq!(
                line.trim().trim_end_matches(','),
                serde_json::to_string(entity).unwrap()
            );
        }
        let decoded = crate::decode_world_json(&bytes).unwrap();
        assert_eq!(data, decoded);
        assert_eq!(bytes, crate::encode("world", &decoded).unwrap());
    }
}
