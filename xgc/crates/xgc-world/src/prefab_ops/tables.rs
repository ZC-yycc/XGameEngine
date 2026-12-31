//! 动画事件和 LOD 都是有序双列表。只改一列时，另一列必须在基底里唯一匹配。
//! 先对完整基底解析所有键，再按实际地址查重和写入，不能边写边找下一行。
use crate::{
    Animator, Component, ComponentId, FieldPath, LodGroup, PrefabFieldOverride, Value, World,
};
use std::collections::BTreeSet;
use xgc_base::EntityId;

#[derive(Clone, Copy)]
struct Table {
    component: ComponentId,
    root: &'static str,
    text: &'static str,
    number: &'static str,
    number_key: &'static str,
    label: &'static str,
}
const EVENTS: Table = Table {
    component: Animator::ID,
    root: "events",
    text: "name",
    number: "time",
    number_key: "time",
    label: "动画事件",
};
const LOD: Table = Table {
    component: LodGroup::ID,
    root: "levels",
    text: "model",
    number: "max_distance",
    number_key: "distance",
    label: "LOD 层级",
};
fn table(component: ComponentId, field: &str) -> Option<Table> {
    [EVENTS, LOD]
        .into_iter()
        .find(|t| t.component == component && t.root == field)
}

fn canonical(n: f32) -> String {
    if n == 0. {
        "0".into()
    } else {
        n.to_string()
    }
}

impl Table {
    fn row(self, value: &Value) -> Result<(&str, f32), String> {
        let invalid = || format!("{}记录无效", self.label);
        let Value::Struct(fields) = value else {
            return Err(invalid());
        };
        let Some(Value::String(text)) = fields.get(self.text) else {
            return Err(invalid());
        };
        let Some(Value::F64(number)) = fields.get(self.number) else {
            return Err(invalid());
        };
        Ok((text, *number as f32))
    }

    fn changes(
        self,
        source_id: EntityId,
        before: &Value,
        after: &Value,
    ) -> Result<Vec<PrefabFieldOverride>, String> {
        let (Value::List(from), Value::List(to)) = (before, after) else {
            return Err(format!("缺少{}表", self.label));
        };
        let entry = |field_path: String, value: Value| PrefabFieldOverride {
            source_id,
            component: self.component,
            field_path,
            value,
        };
        let whole = || vec![entry(self.root.into(), after.clone())];
        if from.len() != to.len() {
            return Ok(whole());
        }
        let mut changes = Vec::new();
        let mut previous = BTreeSet::new();
        let mut next = BTreeSet::new();
        for (old, new) in from.iter().zip(to) {
            if old == new {
                continue;
            }
            let (left, n) = self.row(old)?;
            let (right, m) = self.row(new)?;
            let number = canonical(n);
            previous.insert((left, number.clone()));
            next.insert((right, canonical(m)));
            let (key, leaf, value) = if left != right && n != m {
                (format!("pair:{number}:{left}"), String::new(), new.clone())
            } else if left != right {
                (
                    format!("{}:{number}", self.number_key),
                    format!(".{}", self.text),
                    Value::String(right.into()),
                )
            } else {
                (
                    format!("{}:{left}", self.text),
                    format!(".{}", self.number),
                    Value::F64(f64::from(m)),
                )
            };
            // 单事件允许继续改名和调时。单档 LOD 也有明确的模型或距离，基底可能继续增档。
            let key = if self.component == Animator::ID && from.len() == 1 {
                "single"
            } else {
                &key
            };
            changes.push(entry(
                format!("{}{}{leaf}", self.root, FieldPath::key_segment(key)),
                value,
            ));
        }
        // 完整行换位会改变顺序。逐项交换值可能在基底以后重排时把结果交换回去。
        if !previous.is_disjoint(&next) {
            return Ok(whole());
        }
        Ok(changes)
    }

    fn parse_number(self, s: &str) -> Result<f32, String> {
        let invalid = || format!("{}定位需要精确的单精度数值", self.label);
        let n = s.parse::<f32>().map_err(|_| invalid())?;
        if !n.is_finite() || canonical(n) != s || (self.component == Animator::ID && n < 0.) {
            return Err(invalid());
        }
        Ok(n)
    }

    // 两列都提供时匹配原行。只允许单事件省略两列。
    fn binding(self, path: &FieldPath) -> Result<(Option<&str>, Option<f32>), String> {
        let invalid = || format!("{}覆盖键与字段不匹配", self.label);
        let (key, field) = path
            .keyed_member()
            .ok_or_else(|| format!("{}覆盖需要定位键，不能使用列表下标", self.label))?;
        if self.component == Animator::ID
            && key == "single"
            && matches!(field, None | Some("name" | "time"))
        {
            return Ok((None, None));
        }
        let (kind, value) = key.split_once(':').ok_or_else(invalid)?;
        match (kind, field) {
            (k, Some(f)) if k == self.text && f == self.number && !value.trim().is_empty() => {
                Ok((Some(value), None))
            }
            (k, Some(f)) if k == self.number_key && f == self.text => {
                Ok((None, Some(self.parse_number(value)?)))
            }
            ("pair", None) => {
                let (n, text) = value.split_once(':').ok_or_else(invalid)?;
                Ok((Some(text), Some(self.parse_number(n)?)))
            }
            _ => Err(invalid()),
        }
    }
    fn locate<'a>(
        self,
        rows: impl Iterator<Item = (&'a str, f32)>,
        text: Option<&str>,
        number: Option<f32>,
    ) -> Result<usize, String> {
        let mut matching = rows
            .enumerate()
            .filter(|(_, (s, n))| text.is_none_or(|t| t == *s) && number.is_none_or(|t| t == *n));
        let (i, _) = matching
            .next()
            .ok_or_else(|| format!("找不到对应的{}", self.label))?;
        if matching.next().is_some() {
            return Err(format!("多个{}匹配同一定位键", self.label));
        }
        Ok(i)
    }

    fn resolve(self, world: &World, entity: EntityId, path: &FieldPath) -> Result<String, String> {
        let (text, number) = self.binding(path)?;
        let id = world.key(entity).ok_or("找不到源对象")?;
        let i = if self.component == Animator::ID {
            let events = &world
                .get::<Animator>(id)
                .ok_or("变体缺少动画事件表")?
                .events;
            self.locate(
                events.iter().map(|e| (e.name.as_str(), e.time)),
                text,
                number,
            )?
        } else {
            let levels = world.get::<LodGroup>(id).ok_or("变体缺少 LOD 层级表")?;
            level_index(levels, text, number)?
        };
        let mut address = format!("{}[{i}]", self.root);
        if let Some((_, Some(leaf))) = path.keyed_member() {
            address.push('.');
            address.push_str(leaf);
        }
        Ok(address)
    }
}

fn level_index(
    group: &LodGroup,
    model: Option<&str>,
    distance: Option<f32>,
) -> Result<usize, String> {
    LOD.locate(
        group
            .levels
            .iter()
            .map(|l| (l.model.as_str(), l.max_distance)),
        model,
        distance,
    )
}

/// 还原只改一列。首选、各实例及对应来源都要能唯一找到另一列，整档不能按位置还原。
pub(super) fn lod_paths(
    world: &World,
    first: EntityId,
    entity: EntityId,
    source: &crate::EntityData,
    path: &FieldPath,
    leaf: &str,
) -> Result<(String, String, crate::LodLevel), String> {
    let group = |id| {
        world
            .key(id)
            .and_then(|key| world.get::<LodGroup>(key))
            .ok_or("实例缺少 LOD 层级表")
    };
    let anchor = group(first)?;
    let local = group(entity)?;
    let origin = super::read_component::<LodGroup>(
        source
            .components
            .iter()
            .find(|c| c.component == LodGroup::ID)
            .ok_or("来源缺少 LOD 层级表")?,
    )?;
    let mut index = None;
    let here = path.map_indices(|_, i| {
        let level = anchor.levels.get(i).ok_or("缺少所选 LOD 层级")?;
        let (model, distance) = match leaf {
            "max_distance" if !level.model.trim().is_empty() => (Some(level.model.as_str()), None),
            "model" if level.max_distance.is_finite() => (None, Some(level.max_distance)),
            _ => return Err("请选择有明确对应项的模型或距离字段".into()),
        };
        level_index(anchor, model, distance)?;
        index = Some(level_index(&origin, model, distance)?);
        level_index(local, model, distance)
    })?;
    let i = index.ok_or("未指定 LOD 层级")?;
    let level = &origin.levels[i];
    if !level.max_distance.is_finite() || level.model.trim().is_empty() {
        return Err("来源 LOD 模型或距离无效".into());
    }
    let there = path.map_indices(|_, _| Ok(i))?;
    Ok((here, there, level.clone()))
}

impl PrefabFieldOverride {
    pub fn table_changes(
        source_id: EntityId,
        component: ComponentId,
        root: &str,
        before: &Value,
        after: &Value,
    ) -> Result<Option<Vec<Self>>, String> {
        table(component, root)
            .map(|t| t.changes(source_id, before, after))
            .transpose()
    }

    /// 写回窗口按实际解析规则显示定位所用的原模型、距离或两者。
    pub fn lod_binding(path: &FieldPath) -> Result<(Option<&str>, Option<f32>), String> {
        if path.root() != LOD.root {
            return Err("不是 LOD 层级表".into());
        }
        LOD.binding(path)
    }

    pub(super) fn table_address(
        &self,
        world: &World,
        path: &FieldPath,
    ) -> Option<Result<String, String>> {
        table(self.component, path.root()).map(|t| t.resolve(world, self.source_id, path))
    }
}
