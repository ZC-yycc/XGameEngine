//! 每个脚本挂载独占状态表。绑定在调用时取表，热重载初始化候选模块时才能切到临时表。

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, Table, Value};

pub(super) fn register(lua: &Lua) -> mlua::Result<Rc<RefCell<Table>>> {
    let globals = lua.globals();
    let state = Rc::new(RefCell::new(lua.create_table()?));

    let get = Rc::clone(&state);
    globals.set(
        "state_get",
        lua.create_function(move |_, (_ctx, key): (Value, String)| {
            get.borrow().raw_get::<Value>(key)
        })?,
    )?;
    let get_or = Rc::clone(&state);
    globals.set(
        "state_get_or",
        lua.create_function(move |_, (_ctx, key, default): (Value, String, Value)| {
            let value = get_or.borrow().raw_get::<Value>(key)?;
            Ok(if value.is_nil() { default } else { value })
        })?,
    )?;
    let set = Rc::clone(&state);
    globals.set(
        "state_set",
        lua.create_function(move |_, (_ctx, key, value): (Value, String, Value)| {
            set.borrow().raw_set(key, value)
        })?,
    )?;
    let has = Rc::clone(&state);
    globals.set(
        "state_has",
        lua.create_function(move |_, (_ctx, key): (Value, String)| has.borrow().contains_key(key))?,
    )?;
    let remove = Rc::clone(&state);
    globals.set(
        "state_remove",
        lua.create_function(move |_, (_ctx, key): (Value, String)| {
            remove.borrow().raw_set(key, Value::Nil)
        })?,
    )?;
    let clear = Rc::clone(&state);
    globals.set(
        "state_clear",
        lua.create_function(move |_, _ctx: Value| clear.borrow().clear())?,
    )?;
    Ok(state)
}
