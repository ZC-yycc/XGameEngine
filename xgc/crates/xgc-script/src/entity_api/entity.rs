//! 旧端实体查询与操作的脚本 API 注册；缺失实体按旧端默认值 / no-op 处理。

use std::rc::Rc;

use glam::Vec3;
use mlua::Lua;
use xgc_base::EntityId;
use xgc_world::{Command, Component, MeshRenderer, Value as FieldValue};

use super::{
    axis_direction, component, destroy_entity, quat, raw_id, set_field, set_parent,
    set_transform_field, vec3, Commands, View,
};
use crate::engine_api::{push_set, vector_table};
use crate::rotation::{euler_to_quat, quat_to_euler};

pub(super) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    self_id: u64,
) -> Result<(), String> {
    let globals = lua.globals();
    let count_view = Rc::clone(view);
    globals
        .set(
            "entity_count",
            lua.create_function(move |_, _ctx: mlua::Value| {
                Ok(count_view.borrow().entity_count() as i64)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let at_view = Rc::clone(view);
    globals
        .set(
            "entity_at",
            lua.create_function(move |_, (_ctx, index): (mlua::Value, i64)| {
                if index < 0 {
                    return Ok(0i64);
                }
                Ok(at_view
                    .borrow()
                    .entity_at(index as usize)
                    .map_or(0, |id| id as i64))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let model_view = Rc::clone(view);
    globals
        .set(
            "entity_model",
            lua.create_function(move |_, (_ctx, id): (mlua::Value, i64)| {
                let model = raw_id(id)
                    .and_then(|id| model_view.borrow().entity(id).map(|row| row.model.clone()))
                    .unwrap_or_default();
                Ok(model)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_model_commands = Rc::clone(commands);
    let set_model_view = Rc::clone(view);
    globals
        .set(
            "set_entity_model",
            lua.create_function(move |_, (_ctx, id, model): (mlua::Value, i64, String)| {
                let Some(id) = raw_id(id) else {
                    return Ok(());
                };
                let mut view = set_model_view.borrow_mut();
                let Some(row) = view.entity(id) else {
                    return Ok(());
                };
                if row.has_mesh {
                    push_set(
                        &set_model_commands,
                        id,
                        MeshRenderer::ID,
                        "model",
                        FieldValue::String(model.clone()),
                    );
                    if let Some(row) = view.entity_mut(id) {
                        row.model = model;
                    }
                } else {
                    let mut data = component("render.mesh");
                    set_field(&mut data, "model", FieldValue::String(model.clone()));
                    if let Some(row) = view.entity_mut(id) {
                        row.model = model;
                        row.has_mesh = true;
                    }
                    set_model_commands.borrow_mut().push(Command::AddComponent {
                        entity: EntityId::from_raw(id),
                        component: data,
                    });
                }
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let entity_scale_view = Rc::clone(view);
    globals
        .set(
            "entity_scale",
            lua.create_function(move |lua, (_ctx, id): (mlua::Value, i64)| {
                let scale = raw_id(id)
                    .and_then(|id| {
                        entity_scale_view
                            .borrow()
                            .entity(id)
                            .and_then(|row| row.scale)
                    })
                    .unwrap_or([1.0; 3]);
                vector_table(lua, scale)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_entity_scale_commands = Rc::clone(commands);
    let set_entity_scale_view = Rc::clone(view);
    globals
        .set(
            "set_entity_scale",
            lua.create_function(
                move |_, (_ctx, id, x, y, z): (mlua::Value, i64, f32, f32, f32)| {
                    let Some(id) = raw_id(id) else {
                        return Ok(());
                    };
                    set_transform_field(
                        &set_entity_scale_commands,
                        &mut set_entity_scale_view.borrow_mut(),
                        id,
                        "scale",
                        vec3([x, y, z]),
                    );
                    Ok(())
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let entity_rot_view = Rc::clone(view);
    globals
        .set(
            "entity_rot",
            lua.create_function(move |lua, (_ctx, id): (mlua::Value, i64)| {
                let rotation = raw_id(id)
                    .and_then(|id| entity_rot_view.borrow().entity(id).map(|row| row.rotation))
                    .unwrap_or([0.0, 0.0, 0.0, 1.0]);
                vector_table(lua, quat_to_euler(rotation))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_entity_rot_commands = Rc::clone(commands);
    let set_entity_rot_view = Rc::clone(view);
    globals
        .set(
            "set_entity_rot",
            lua.create_function(
                move |_, (_ctx, id, x, y, z): (mlua::Value, i64, f32, f32, f32)| {
                    let Some(id) = raw_id(id) else {
                        return Ok(());
                    };
                    set_transform_field(
                        &set_entity_rot_commands,
                        &mut set_entity_rot_view.borrow_mut(),
                        id,
                        "rotation",
                        quat(euler_to_quat([x, y, z])),
                    );
                    Ok(())
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let entity_forward_view = Rc::clone(view);
    globals
        .set(
            "entity_forward",
            lua.create_function(move |lua, (_ctx, id): (mlua::Value, i64)| {
                let direction = raw_id(id)
                    .and_then(|id| {
                        let mut view = entity_forward_view.borrow_mut();
                        view.entity(id)?;
                        Some(axis_direction(&mut view, id, Vec3::Z))
                    })
                    .unwrap_or([0.0, 0.0, 1.0]);
                vector_table(lua, direction)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_entity_pos_commands = Rc::clone(commands);
    let set_entity_pos_view = Rc::clone(view);
    globals
        .set(
            "set_entity_pos",
            lua.create_function(
                move |_, (_ctx, id, x, y, z): (mlua::Value, i64, f32, f32, f32)| {
                    let Some(id) = raw_id(id) else {
                        return Ok(());
                    };
                    let mut view = set_entity_pos_view.borrow_mut();
                    if view.entity(id).is_none() {
                        return Ok(());
                    }
                    let local = view.local_position(id, [x, y, z]);
                    set_transform_field(
                        &set_entity_pos_commands,
                        &mut view,
                        id,
                        "position",
                        vec3(local),
                    );
                    Ok(())
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let distance_view = Rc::clone(view);
    let distance_self = self_id;
    globals
        .set(
            "distance_to",
            lua.create_function(move |_, (_ctx, id): (mlua::Value, i64)| {
                let Some(id) = raw_id(id) else {
                    return Ok(0.0f32);
                };
                let mut view = distance_view.borrow_mut();
                let (Some(a), Some(b)) =
                    (view.world_position(distance_self), view.world_position(id))
                else {
                    return Ok(0.0f32);
                };
                Ok((Vec3::from_array(a) - Vec3::from_array(b)).length())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let destroy_commands = Rc::clone(commands);
    let destroy_view = Rc::clone(view);
    globals
        .set(
            "destroy",
            lua.create_function(move |_, (_ctx, id): (mlua::Value, i64)| {
                if let Some(id) = raw_id(id) {
                    destroy_entity(&mut destroy_view.borrow_mut(), &destroy_commands, id);
                }
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let parent_commands = Rc::clone(commands);
    let parent_view = Rc::clone(view);
    globals
        .set(
            "set_parent",
            lua.create_function(move |_, (_ctx, child, parent): (mlua::Value, i64, i64)| {
                set_parent(
                    &mut parent_view.borrow_mut(),
                    &parent_commands,
                    child,
                    parent,
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    Ok(())
}
