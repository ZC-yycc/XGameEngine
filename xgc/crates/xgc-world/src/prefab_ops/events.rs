//! 事件随 Animator 共享，没有独立 ID。还原时间时按名字，还原名字时按精确时刻。
use super::read_component;
use crate::{
    AnimEvent, Animator, Component, EntityData, FieldPath, PrefabFieldOverride, Value, World,
};
use xgc_base::EntityId;

fn unique(table: &[AnimEvent], event: &AnimEvent, rename: bool) -> Result<usize, String> {
    locate(table, |e| {
        if rename {
            e.time == event.time
        } else {
            e.name == event.name
        }
    })
}

fn locate(table: &[AnimEvent], matches: impl Fn(&AnimEvent) -> bool) -> Result<usize, String> {
    let mut found = table.iter().enumerate().filter(|(_, e)| matches(e));
    let (i, _) = found.next().ok_or("找不到对应的动画事件")?;
    if found.next().is_some() {
        return Err("多个动画事件匹配同一名称或时刻".into());
    }
    Ok(i)
}

pub(super) fn paths(
    world: &World,
    first: EntityId,
    entity: EntityId,
    source: &EntityData,
    path: &FieldPath,
    leaf: &str,
) -> Result<(String, String, AnimEvent), String> {
    let table = |id| {
        let key = world.key(id).ok_or("缺少实例")?;
        world
            .get::<Animator>(key)
            .map(|a| a.events.as_slice())
            .ok_or("实例缺少 Animator")
    };
    let anchor = table(first)?;
    let local = table(entity)?;
    let target = read_component::<Animator>(
        source
            .components
            .iter()
            .find(|c| c.component == Animator::ID)
            .ok_or("来源缺少 Animator")?,
    )?;
    let origin = &target.events;
    let rename = leaf == "name";
    let mut source_index = None;
    let local_path = path.map_indices(|_, i| {
        let event = anchor.get(i).ok_or("缺少所选动画事件")?;
        let index = if first == entity {
            i
        } else {
            unique(anchor, event, rename)?;
            unique(local, event, rename)?
        };
        let selected = &local[index];
        // 两端都只有一条记录时仍可单独还原已经改名又调过时间的事件。
        let old = if local.len() == 1 && origin.len() == 1 {
            0
        } else {
            if !rename && selected.name.trim().is_empty() {
                return Err("所选事件缺少名称".into());
            }
            unique(local, selected, rename)?;
            unique(origin, selected, rename)?
        };
        if origin[old].name.trim().is_empty() {
            return Err("来源事件名称为空".into());
        }
        source_index = Some(old);
        Ok(index)
    })?;
    let old = source_index.ok_or("未选择动画事件")?;
    let origin_path = path.map_indices(|_, _| Ok(old))?;
    Ok((local_path, origin_path, origin[old].clone()))
}

// 每个覆盖先在本层未修改的表上定位，再按真实下标统一查重。
// 只有唯一事件允许基底继续改名或调时。多条记录中两列都改变时要求原行整体匹配。
impl PrefabFieldOverride {
    pub fn event_changes(
        source_id: EntityId,
        before: &Value,
        after: &Value,
    ) -> Result<Vec<Self>, String> {
        let (Value::List(from), Value::List(to)) = (before, after) else {
            return Err("变体缺少动画事件表".into());
        };
        let entry = |field_path: String, value: Value| Self {
            source_id,
            component: Animator::ID,
            field_path,
            value,
        };
        if from.len() != to.len() {
            return Ok(vec![entry("events".into(), after.clone())]);
        }
        let mut changes = Vec::new();
        let mut previous = std::collections::BTreeSet::new();
        let mut next = std::collections::BTreeSet::new();
        for (old, new) in from.iter().zip(to) {
            if old == new {
                continue;
            }
            let a = AnimEvent::from_value(old)?;
            let b = AnimEvent::from_value(new)?;
            let seconds = canonical_time(a.time);
            // 完整事件从一个改动行移到另一行时，作者改变的是顺序。
            // 逐行交换值会在基底也重排后把顺序再交换一次。
            previous.insert((a.name.clone(), seconds.clone()));
            next.insert((b.name.clone(), canonical_time(b.time)));
            let (key, leaf, value) = if a.name != b.name && a.time != b.time {
                (format!("pair:{seconds}:{}", a.name), "", new.clone())
            } else if a.name != b.name {
                (format!("time:{seconds}"), ".name", Value::String(b.name))
            } else {
                (
                    format!("name:{}", a.name),
                    ".time",
                    Value::F64(f64::from(b.time)),
                )
            };
            let key = if from.len() == 1 { "single" } else { &key };
            changes.push(entry(
                format!("events{}{leaf}", FieldPath::key_segment(key)),
                value,
            ));
        }
        if !previous.is_disjoint(&next) {
            return Ok(vec![entry("events".into(), after.clone())]);
        }
        Ok(changes)
    }
}

fn canonical_time(t: f32) -> String {
    if t == 0. {
        "0".into()
    } else {
        t.to_string()
    }
}

fn seconds(s: &str) -> Result<f32, String> {
    let t = s.parse::<f32>().map_err(|_| "动画事件时刻无效")?;
    if !t.is_finite() || t < 0. || canonical_time(t) != s {
        return Err("动画事件时刻必须是精确的单精度秒数".into());
    }
    Ok(t)
}

pub(super) fn resolve(world: &World, id: EntityId, path: &FieldPath) -> Result<String, String> {
    let table = &world
        .key(id)
        .and_then(|k| world.get::<Animator>(k))
        .ok_or("变体缺少动画事件表")?
        .events;
    let (key, field) = path
        .keyed_member()
        .ok_or("动画事件覆盖需要定位键，不能使用列表下标")?;
    let invalid = "动画事件覆盖键与字段不匹配";
    let i = match (key, field) {
        ("single", None | Some("name" | "time")) => {
            if table.len() != 1 {
                return Err("变体要求基底恰有一个动画事件".into());
            }
            0
        }
        (_, Some("time")) => {
            let name = key
                .strip_prefix("name:")
                .filter(|s| !s.trim().is_empty())
                .ok_or(invalid)?;
            locate(table, |row| row.name == name)?
        }
        (_, Some("name")) => {
            let t = seconds(key.strip_prefix("time:").ok_or(invalid)?)?;
            locate(table, |row| row.time == t)?
        }
        (_, None) => {
            let (s, name) = key
                .strip_prefix("pair:")
                .and_then(|k| k.split_once(':'))
                .ok_or(invalid)?;
            let event = AnimEvent::new(name, seconds(s)?);
            locate(table, |row| row == &event)?
        }
        _ => return Err(invalid.into()),
    };
    Ok(match field {
        Some(leaf) => format!("events[{i}].{leaf}"),
        None => format!("events[{i}]"),
    })
}
