//! 形变目标（morph target）脚本 API：逐下标读写权重。
//!
//! 目标名属于渲染模型，脚本只能按 glTF `targets[]` 的顺序访问。权重写进
//! `render.morph` 组件；同帧读取必须叠加命令队列里尚未提交的 `xgc.add` /
//! `set_morph`，否则连续写两个目标会按旧权重发命令而丢掉前一次修改。

use std::rc::Rc;

use mlua::{Lua, Value as LuaValue};
use xgc_base::EntityId;
use xgc_world::{Command, Component, ComponentData, Morph, Value as FieldValue};

use crate::engine_api::{push_set, Commands, View};

/// 旧脚本层对目标下标的上限；超过一律拒绝，避免脚本把场景文件写成巨数组。
const MAX_MORPH_TARGETS: usize = 256;

fn raw_id(id: i64) -> Option<u64> {
    (id >= 0).then_some(id as u64)
}

fn field_weights(value: &FieldValue) -> Option<Vec<f32>> {
    let FieldValue::List(items) = value else {
        return None;
    };
    Some(
        items
            .iter()
            .map(|item| item.as_f32().unwrap_or(0.0))
            .collect(),
    )
}

fn state_from_fields(fields: &[(String, FieldValue)]) -> Vec<f32> {
    fields
        .iter()
        .find(|(field, _)| field == "weights")
        .and_then(|(_, value)| field_weights(value))
        .unwrap_or_default()
}

/// 读「视图刷新值 + 同帧命令队列」的权重；`None` 表示实体没有 `render.morph`。
fn current_weights(view: &View, commands: &Commands, id: u64) -> Option<Vec<f32>> {
    let mut weights = {
        let view = view.borrow();
        let row = view.entity(id)?;
        row.has_morph.then(|| row.morph_weights.clone())
    };
    let entity = EntityId::from_raw(id);
    for command in commands.borrow().iter() {
        match command {
            Command::AddComponent {
                entity: target,
                component,
            } if *target == entity && component.component == Morph::ID => {
                weights = Some(state_from_fields(&component.fields));
            }
            Command::RemoveComponent {
                entity: target,
                component,
            } if *target == entity && *component == Morph::ID => weights = None,
            Command::SetField {
                entity: target,
                component,
                field,
                value,
            } if *target == entity
                && *component == Morph::ID
                && field == "weights"
                && weights.is_some() =>
            {
                weights = Some(field_weights(value).unwrap_or_default());
            }
            _ => {}
        }
    }
    weights
}

fn sync_view(view: &View, id: u64, weights: Option<&[f32]>) {
    let mut view = view.borrow_mut();
    let Some(row) = view.entity_mut(id) else {
        return;
    };
    match weights {
        Some(weights) => {
            row.has_morph = true;
            row.morph_weights = weights.to_vec();
        }
        None => {
            row.has_morph = false;
            row.morph_weights.clear();
        }
    }
}

fn push_add(commands: &Commands, id: u64, weights: &[f32]) {
    let component = ComponentData::from_component(&Morph {
        weights: weights.to_vec(),
    });
    commands.borrow_mut().push(Command::AddComponent {
        entity: EntityId::from_raw(id),
        component,
    });
}

fn push_weights(commands: &Commands, id: u64, weights: &[f32]) {
    let list = weights
        .iter()
        .map(|weight| FieldValue::F64(f64::from(*weight)))
        .collect();
    push_set(commands, id, Morph::ID, "weights", FieldValue::List(list));
}

pub(crate) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    _self_id: u64,
) -> Result<(), String> {
    let globals = lua.globals();

    let morph_view = Rc::clone(view);
    let morph_commands = Rc::clone(commands);
    globals
        .set(
            "morph",
            lua.create_function(move |_, (_ctx, id, target): (LuaValue, i64, i64)| {
                let Some(id) = raw_id(id) else {
                    return Ok(0.0_f32);
                };
                let target = target.max(0) as usize;
                if target >= MAX_MORPH_TARGETS {
                    return Ok(0.0_f32);
                }
                let value = current_weights(&morph_view, &morph_commands, id)
                    .and_then(|weights| weights.get(target).copied())
                    .unwrap_or(0.0);
                Ok(value)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_view = Rc::clone(view);
    let set_commands = Rc::clone(commands);
    globals
        .set(
            "set_morph",
            lua.create_function(
                move |_, (_ctx, id, target, value): (LuaValue, i64, i64, f32)| {
                    if !value.is_finite() {
                        return Ok(false);
                    }
                    let Some(id) = raw_id(id) else {
                        return Ok(false);
                    };
                    let target = target.max(0) as usize;
                    if target >= MAX_MORPH_TARGETS {
                        return Ok(false);
                    }
                    if !set_view.borrow().entity(id).is_some() {
                        return Ok(false);
                    }
                    let value = value.clamp(0.0, 1.0);
                    // 必须按队列推演后的状态判断组件是否已存在：同帧先 xgc.add 再
                    // set_morph 时视图还没提交，按视图判断会重复发 AddComponent。
                    let existing = current_weights(&set_view, &set_commands, id);
                    let mut next = existing.clone().unwrap_or_default();
                    let extended = next.len() <= target;
                    if extended {
                        // 稀疏写：缺的目标补 0，否则「只改第 5 个表情」没有写法。
                        next.resize(target + 1, 0.0);
                    }
                    let changed = extended || next[target] != value;
                    next[target] = value;
                    if existing.is_none() {
                        push_add(&set_commands, id, &next);
                    } else if changed {
                        push_weights(&set_commands, id, &next);
                    }
                    sync_view(&set_view, id, Some(&next));
                    Ok(true)
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    Ok(())
}
