//! 旧端存档脚本 API（9 个全局名）。
//!
//! `save_game` / `load_game` 只登记本帧请求（宿主在帧末执行，保留“读档先切场景
//! 再套状态”的顺序）；`has_save` / `save_slots` 立即查宿主注入的 `SaveSource`；
//! 变量表 `save_set/get/remove`、`entity_save_set/get` 直接读写共享的
//! `SaveVars`（所有挂载共用同一张表，初始化预检失败会按检查点回滚）。
//! 值只收有限数字 / 布尔 / UTF-8 字符串；表、函数、实体引用一律拒绝（返回
//! false 或不写入），与旧端 `save_value_of` 一致。

use std::rc::Rc;

use mlua::{Lua, Value};
use xgc_base::EntityId;
use xgc_world::SaveValue;

use crate::engine_api::View;

fn save_value_of(value: Value) -> Option<SaveValue> {
    match value {
        Value::Integer(i) => Some(SaveValue::Number(i as f64)),
        Value::Number(n) if n.is_finite() => Some(SaveValue::Number(n)),
        Value::Boolean(b) => Some(SaveValue::Bool(b)),
        Value::String(s) => s
            .to_str()
            .ok()
            .map(|text| SaveValue::Text(text.to_string())),
        _ => None,
    }
}

fn lua_save_value(lua: &Lua, value: SaveValue) -> mlua::Result<Value> {
    Ok(match value {
        SaveValue::Number(n) => Value::Number(n),
        SaveValue::Bool(b) => Value::Boolean(b),
        SaveValue::Text(t) => Value::String(lua.create_string(&t)?),
    })
}

pub(crate) fn register(lua: &Lua, view: &View) -> Result<(), String> {
    let globals = lua.globals();

    let request_view = Rc::clone(view);
    globals
        .set(
            "save_game",
            lua.create_function(move |_, (_ctx, slot): (Value, String)| {
                request_view.borrow_mut().request_save(slot);
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let load_view = Rc::clone(view);
    globals
        .set(
            "load_game",
            lua.create_function(move |_, (_ctx, slot): (Value, String)| {
                load_view.borrow_mut().request_load(slot);
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let has_view = Rc::clone(view);
    globals
        .set(
            "has_save",
            lua.create_function(move |_, (_ctx, slot): (Value, String)| {
                Ok(has_view.borrow().has_save(&slot))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let slots_view = Rc::clone(view);
    globals
        .set(
            "save_slots",
            lua.create_function(move |lua, _ctx: Value| {
                let slots = slots_view.borrow().save_slots();
                let table = lua.create_table()?;
                for (index, slot) in slots.into_iter().enumerate() {
                    // 1 起（Lua 惯例）：返回数组式表，`#slots` 直接可用。
                    table.set(index + 1, slot)?;
                }
                Ok(table)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_view = Rc::clone(view);
    globals
        .set(
            "save_set",
            lua.create_function(move |_, (_ctx, key, value): (Value, String, Value)| {
                let Some(value) = save_value_of(value) else {
                    return Ok(false);
                };
                Ok(set_view.borrow_mut().set_save_var(&key, value))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let get_view = Rc::clone(view);
    globals
        .set(
            "save_get",
            lua.create_function(move |lua, (_ctx, key): (Value, String)| {
                let value = get_view.borrow().save_var(&key).cloned();
                match value {
                    Some(value) => Ok(Some(lua_save_value(lua, value)?)),
                    None => Ok(None),
                }
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let remove_view = Rc::clone(view);
    globals
        .set(
            "save_remove",
            lua.create_function(move |_, (_ctx, key): (Value, String)| {
                Ok(remove_view.borrow_mut().remove_save_var(&key))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let eset_view = Rc::clone(view);
    globals
        .set(
            "entity_save_set",
            lua.create_function(
                move |_, (_ctx, id, key, value): (Value, i64, String, Value)| {
                    let Some(value) = save_value_of(value) else {
                        return Ok(false);
                    };
                    // 旧端 id_of 直接按位转为无符号：0 是合法实体，负数按原值映射
                    // （存档变量表允许悬空 ID，读档时找不到实体再跳过）。
                    let id = EntityId::from_raw(id as u64);
                    Ok(eset_view.borrow_mut().set_entity_save_var(id, &key, value))
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let eget_view = Rc::clone(view);
    globals
        .set(
            "entity_save_get",
            lua.create_function(move |lua, (_ctx, id, key): (Value, i64, String)| {
                let id = EntityId::from_raw(id as u64);
                let value = eget_view.borrow().entity_save_var(id, &key).cloned();
                match value {
                    Some(value) => Ok(Some(lua_save_value(lua, value)?)),
                    None => Ok(None),
                }
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    Ok(())
}
