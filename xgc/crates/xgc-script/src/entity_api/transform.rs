//! 旧端自变换脚本 API 的注册；写操作经帧末命令并同步帧内视图。

use std::rc::Rc;

use glam::Vec3;
use mlua::Lua;

use super::{axis_direction, rotate_self, set_transform_field, vec3, Commands, View};
use crate::engine_api::vector_table;

pub(super) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    self_id: u64,
) -> Result<(), String> {
    let globals = lua.globals();

    let local_pos_view = Rc::clone(view);
    globals
        .set(
            "local_pos",
            lua.create_function(move |lua, _ctx: mlua::Value| {
                let position = local_pos_view
                    .borrow()
                    .entity(self_id)
                    .and_then(|row| row.position)
                    .unwrap_or([0.0; 3]);
                vector_table(lua, position)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_local_pos_commands = Rc::clone(commands);
    let set_local_pos_view = Rc::clone(view);
    globals
        .set(
            "set_local_pos",
            lua.create_function(move |_, (_ctx, x, y, z): (mlua::Value, f32, f32, f32)| {
                set_transform_field(
                    &set_local_pos_commands,
                    &mut set_local_pos_view.borrow_mut(),
                    self_id,
                    "position",
                    vec3([x, y, z]),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let translate_commands = Rc::clone(commands);
    let translate_view = Rc::clone(view);
    globals
        .set(
            "translate",
            lua.create_function(move |_, (_ctx, x, y, z): (mlua::Value, f32, f32, f32)| {
                let mut view = translate_view.borrow_mut();
                let Some(position) = view.world_position(self_id) else {
                    return Ok(());
                };
                let world = [position[0] + x, position[1] + y, position[2] + z];
                let local = view.local_position(self_id, world);
                set_transform_field(
                    &translate_commands,
                    &mut view,
                    self_id,
                    "position",
                    vec3(local),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let rotate_commands = Rc::clone(commands);
    let rotate_view = Rc::clone(view);
    globals
        .set(
            "rotate",
            lua.create_function(move |_, (_ctx, x, y, z): (mlua::Value, f32, f32, f32)| {
                rotate_self(
                    &mut rotate_view.borrow_mut(),
                    &rotate_commands,
                    self_id,
                    [x, y, z],
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let scale_view = Rc::clone(view);
    globals
        .set(
            "scale",
            lua.create_function(move |lua, _ctx: mlua::Value| {
                let scale = scale_view
                    .borrow()
                    .entity(self_id)
                    .and_then(|row| row.scale)
                    .unwrap_or([1.0; 3]);
                vector_table(lua, scale)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_scale_commands = Rc::clone(commands);
    let set_scale_view = Rc::clone(view);
    globals
        .set(
            "set_scale",
            lua.create_function(move |_, (_ctx, x, y, z): (mlua::Value, f32, f32, f32)| {
                set_transform_field(
                    &set_scale_commands,
                    &mut set_scale_view.borrow_mut(),
                    self_id,
                    "scale",
                    vec3([x, y, z]),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    for (name, axis) in [("forward", Vec3::Z), ("right", Vec3::X), ("up", Vec3::Y)] {
        let dir_view = Rc::clone(view);
        globals
            .set(
                name,
                lua.create_function(move |lua, _ctx: mlua::Value| {
                    let direction = axis_direction(&mut dir_view.borrow_mut(), self_id, axis);
                    vector_table(lua, direction)
                })
                .map_err(|err| err.to_string())?,
            )
            .map_err(|err| err.to_string())?;
    }

    let self_name_view = Rc::clone(view);
    globals
        .set(
            "self_name",
            lua.create_function(move |_, _ctx: mlua::Value| {
                let name = self_name_view
                    .borrow()
                    .entity(self_id)
                    .map(|row| row.name.clone())
                    .unwrap_or_default();
                Ok(name)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    Ok(())
}
