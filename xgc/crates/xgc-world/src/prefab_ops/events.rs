//! 事件随 Animator 共享，没有独立 ID。还原时间时按名字，还原名字时按精确时刻。
use super::read_component;
use crate::{AnimEvent, Animator, Component, EntityData, FieldPath, World};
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
