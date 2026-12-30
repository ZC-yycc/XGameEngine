//! 挂载和独立宿主共用签名解码；Lua 表访问可能重入，转换时不能占用 RefCell。
use crate::{
    lua_value::{lua_to_field_value, value_to_lua},
    ScriptView,
};
use mlua::{Error::RuntimeError, Lua, Result, Table, Value as LuaValue, Variadic};
use std::{cell::RefCell, rc::Rc};
use xgc_base::EntityId;
use xgc_world::{Command, ComponentId, MethodAccess, MethodSchema, Value, World};

type Call = (u64, String, String, Variadic<LuaValue>);

fn decode(method: &MethodSchema, args: Variadic<LuaValue>) -> Result<Vec<Value>> {
    if !method.allows(MethodAccess::Script) || args.len() != method.parameters.len() {
        return Err(RuntimeError(format!("Invalid call to {}", method.name)));
    }
    args.into_iter()
        .zip(&method.parameters)
        .map(|(v, p)| lua_to_field_value(v, p))
        .collect()
}

fn encode(lua: &Lua, value: Option<&Value>) -> Result<LuaValue> {
    value.map_or(Ok(LuaValue::Nil), |v| value_to_lua(lua, v))
}

fn signatures<'a>(lua: &Lua, methods: impl IntoIterator<Item = &'a MethodSchema>) -> Result<Table> {
    let output = lua.create_table()?;
    for method in methods {
        if !method.allows(MethodAccess::Script) {
            continue;
        }
        let row = lua.create_table()?;
        row.raw_set("name", method.name.as_str())?;
        row.raw_set("summary", method.summary.as_str())?;
        row.raw_set("mutable", method.mutable)?;
        row.raw_set("returns", method.returns.as_ref().map(|p| p.ty.as_str()))?;
        let params = lua.create_table()?;
        for parameter in &method.parameters {
            let p = lua.create_table()?;
            p.raw_set("name", parameter.name.as_str())?;
            p.raw_set("type", parameter.ty.as_str())?;
            params.raw_push(p)?;
        }
        row.raw_set("parameters", params)?;
        output.raw_push(row)?;
    }
    Ok(output)
}

pub(super) fn mounted(
    lua: &Lua,
    api: &Table,
    view: Rc<RefCell<ScriptView>>,
    commands: Rc<RefCell<Vec<Command>>>,
) -> Result<()> {
    let snapshot = Rc::clone(&view);
    api.set(
        "methods",
        lua.create_function(move |lua, (id, component): (u64, String)| {
            let methods = {
                let view = snapshot.borrow();
                let removed = view
                    .methods
                    .component_id(&component)
                    .is_some_and(|cid| view.removed_components.contains(&(id, cid)));
                if view.is_destroyed(id) || removed {
                    vec![]
                } else {
                    view.methods
                        .signatures(EntityId::from_raw(id), &component)
                        .to_vec()
                }
            };
            signatures(lua, methods)
        })?,
    )?;
    api.set(
        "invoke",
        lua.create_function(move |lua, (id, component, name, args): Call| {
            let (cid, method) = view
                .borrow()
                .methods
                .resolve(&component, &name)
                .ok_or_else(|| RuntimeError(format!("Unavailable method {component}.{name}")))?;
            let args = decode(method, args)?;
            let entity = EntityId::from_raw(id);
            if view.borrow().is_destroyed(id)
                || view.borrow().removed_components.contains(&(id, cid))
            {
                return Err(RuntimeError("Method target was removed".into()));
            }
            let call = view
                .borrow()
                .methods
                .call(entity, cid, &name, &args)
                .map_err(RuntimeError)?;
            let result = encode(lua, call.result.as_ref())?;
            for command in &call.commands {
                if let Command::SetField { field, value, .. } = command {
                    view.borrow_mut().stage_field(id, cid, field, value);
                }
            }
            commands.borrow_mut().extend(call.commands);
            Ok(result)
        })?,
    )
}

pub(super) fn direct(lua: &Lua, api: &Table, world: Rc<RefCell<World>>) -> Result<()> {
    let current = Rc::clone(&world);
    api.set(
        "methods",
        lua.create_function(move |lua, (id, component): (u64, String)| {
            let registry = current.borrow().registry();
            let schema = registry.by_name(&component).filter(|s| {
                let world = current.borrow();
                world
                    .key(EntityId::from_raw(id))
                    .is_some_and(|k| world.has_component(k, ComponentId(s.id)))
            });
            signatures(lua, schema.into_iter().flat_map(|s| &s.methods))
        })?,
    )?;
    api.set(
        "invoke",
        lua.create_function(move |lua, (id, component, name, args): Call| {
            let registry = world.borrow().registry();
            let schema = registry
                .by_name(&component)
                .ok_or_else(|| RuntimeError(format!("Missing component {component}")))?;
            let method = schema
                .methods
                .iter()
                .find(|m| m.name == name)
                .ok_or_else(|| RuntimeError(format!("Missing method {name}")))?;
            let args = decode(method, args)?;
            let mut world = world.borrow_mut();
            let call = world
                .plan_method(
                    EntityId::from_raw(id),
                    ComponentId(schema.id),
                    &name,
                    &args,
                    MethodAccess::Script,
                )
                .map_err(RuntimeError)?;
            let result = encode(lua, call.result.as_ref())?;
            if !call.commands.is_empty() {
                let plan = world.plan(call.commands);
                world
                    .apply(&plan)
                    .map_err(|e| RuntimeError(format!("{e:?}")))?;
            }
            Ok(result)
        })?,
    )
}
