//! 用与编辑文档相同的包络和派生字段校验读取原生世界，只替换实体数组的接收方。

mod batch;

use std::fmt;
use std::io::{self, Write};

use serde::de::{DeserializeSeed, Error, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use xgc_base::EntityId;
use xgc_world::{EntityData, World, WorldData};

use crate::{checked_payload, Envelope};

/// 字段顺序不受限制，包括实体数组出现在版本和环境之前。完整文件校验失败不提交任何列。
pub fn restore_world_json(world: &mut World, text: &str) -> Result<(), String> {
    world.restore_world_from(0, |push| read_rows(text, push), |_| {})
}

fn read_rows(
    text: &str,
    push: &mut dyn FnMut(&EntityData) -> Result<(), String>,
) -> Result<WorldData<()>, String> {
    // 每批解码与写列并行，给读取和写入各留一个逻辑处理器。
    let workers = if text.len() >= 2 * 1024 * 1024 {
        std::thread::available_parallelism().map_or(0, |n| n.get().saturating_sub(2).min(4))
    } else {
        0
    };
    let decoded = if workers == 0 {
        read_envelope(text, Rows::Direct(push))
    } else {
        batch::restore(text, workers, push)
    };
    // 必须等解码与建列的结果都返回，再用同一个入口判断包络及错误优先级。
    checked_payload(text.as_bytes(), "world", decoded).map_err(|err| err.to_string())
}

type Decoded = serde_json::Result<Envelope<WorldData<()>>>;

fn read_envelope<'de>(text: &'de str, rows: Rows<'_, 'de>) -> Decoded {
    let mut envelope = Envelope {
        format_version: 0,
        kind: String::new(),
        payload: WorldData::default().with_entities(rows),
    };
    let mut decoder = serde_json::Deserializer::from_str(text);
    Deserialize::deserialize_in_place(&mut decoder, &mut envelope)?;
    decoder.end()?;
    Ok(Envelope {
        format_version: envelope.format_version,
        kind: envelope.kind,
        payload: envelope.payload.with_entities(()),
    })
}

enum Rows<'a, 'de> {
    Direct(&'a mut dyn FnMut(&EntityData) -> Result<(), String>),
    Batches(&'a [batch::Jobs<'de>]),
}

fn empty_row() -> EntityData {
    EntityData::new(EntityId::from_raw(0))
}

impl Rows<'_, '_> {
    fn error<E: Error>(index: usize, error: impl fmt::Display) -> E {
        E::custom(format_args!("第 {} 个实体：{}", index + 1, error))
    }
}

impl<'de> Deserialize<'de> for Rows<'_, 'de> {
    fn deserialize<D: Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        // 行接收方由世界提供，反序列化器不能自行创建或替换。
        Err(D::Error::custom("缺少世界实体接收方"))
    }

    fn deserialize_in_place<D: Deserializer<'de>>(de: D, place: &mut Self) -> Result<(), D::Error> {
        de.deserialize_seq(place)
    }
}

impl<'de> Visitor<'de> for &mut Rows<'_, 'de> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("实体数组")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let push = match self {
            Rows::Direct(push) => push,
            Rows::Batches(jobs) => return batch::split(seq, jobs),
        };
        let mut row = empty_row();
        let mut index = 0;
        while seq
            .next_element_seed(Row(&mut row))
            .map_err(|e| Rows::error::<A::Error>(index, e))?
            .is_some()
        {
            push(&row).map_err(|e| Rows::error::<A::Error>(index, e))?;
            index += 1;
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

    // 只测内存中的原生场景，先独立测正式入口，再用同一行接收方拆分解码和建列成本。
    #[test]
    #[ignore = "S1 原生项目恢复分段计时，须使用独立 Release 进程"]
    fn native_restore_cost() {
        use std::time::{Duration, Instant};
        if cfg!(debug_assertions) {
            panic!("须使用 Release");
        }
        let path = std::env::var("XGC_S1_WORLD").unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        let mut world = World::new();
        let start = Instant::now();
        restore_world_json(&mut world, &text).unwrap();
        let elapsed = start.elapsed();
        let expected = world.state_hash();
        let count = world.len();
        assert!(count > 1);
        drop(world);
        let mut world = World::new();
        let mut build = Duration::ZERO;
        let mut visit = Duration::ZERO;
        let start = Instant::now();
        world
            .restore_world_from(
                0,
                |push| {
                    let header = read_rows(&text, &mut |entity| {
                        let t = Instant::now();
                        push(entity)?;
                        build += t.elapsed();
                        Ok(())
                    })?;
                    visit = start.elapsed();
                    Ok(header)
                },
                |_| {},
            )
            .unwrap();
        let finish = start.elapsed() - visit;
        assert_eq!(world.len(), count);
        assert_eq!(world.state_hash(), expected);
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        println!("S1_RESTORE n={count} world={expected:016x} total={:.4} outside_push={:.4} push={:.4} finish={:.4}",
            ms(elapsed), ms(visit - build), ms(build), ms(finish));
    }

    #[test]
    fn batches_preserve_order_across_partial_rounds_and_empty_arrays() {
        let mut world = World::new();
        for i in 0..513 {
            world.spawn((xgc_world::Name {
                value: format!("行 {i}：[]}}, {{ \\\"\n"),
            },));
        }
        let mut data = world.world_data();
        data.entities.reverse();
        for len in [513, 512, 511, 129, 128, 127, 1, 0] {
            data.entities.truncate(len);
            let text = String::from_utf8(crate::encode("world", &data).unwrap()).unwrap();
            let mut rows = Vec::new();
            let read = batch::restore(&text, 4, &mut |row| {
                rows.push(row.clone());
                Ok(())
            })
            .unwrap();
            assert_eq!(read.payload.with_entities(rows), data);
        }
    }

    #[test]
    fn batch_and_document_reject_the_same_recursive_depth() {
        // 在反射列表的深度边界两侧实测，不把 serde_json 的内部上限写成项目约定。
        let mut data = WorldData::default();
        let mut entity = EntityData::new(EntityId::from_raw(1));
        entity
            .components
            .push(xgc_world::ComponentData::from_component(
                &Transform::default(),
            ));
        data.entities.push(entity);
        let mut value = xgc_world::Value::Bool(true);
        let mut accepted = 0;
        for depth in 1..=70 {
            value = xgc_world::Value::List(vec![value]);
            if depth < 52 {
                continue;
            }
            data.entities[0].components[0].fields[0].1 = value.clone();
            let text = String::from_utf8(crate::encode("world", &data).unwrap()).unwrap();
            let expected = crate::decode_world_json(text.as_bytes()).is_ok();
            let result = batch::restore(&text, 2, &mut |_| Ok(()));
            assert_eq!(result.is_ok(), expected, "嵌套层数 {depth}");
            if expected {
                accepted += 1;
            } else {
                break;
            }
        }
        assert!((1..19).contains(&accepted));
    }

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
