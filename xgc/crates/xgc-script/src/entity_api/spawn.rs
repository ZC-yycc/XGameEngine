//! 旧端生成实体脚本 API：立即分配 ID、同步帧内视图并登记帧末生成命令。

use std::rc::Rc;

use mlua::Lua;
use xgc_base::EntityId;
use xgc_world::{BodyKind, Command, EntityData, Value as FieldValue};

use super::{
    component, set_field, vec3, Commands, View, BODY_KIND_DYNAMIC, BODY_KIND_STATIC, SHAPE_BALL,
    SHAPE_CUBOID,
};
use crate::view::EntityView;

const MODEL_SPHERE: &str = "builtin://sphere";
const MODEL_CUBE: &str = "builtin://cube";

enum BodySpec {
    Ball { radius: f32 },
    Box { half_extents: [f32; 3] },
}

fn spawn_entity(
    view: &View,
    commands: &Commands,
    name: &str,
    model: &str,
    position: [f32; 3],
    scale: [f32; 3],
    body: Option<BodySpec>,
) -> Option<u64> {
    let id = {
        let mut view = view.borrow_mut();
        let id = view.spawn_cursor;
        EntityId::from_raw(id).validate().ok()?;
        if view.entity(id).is_some() {
            return None;
        }
        view.spawn_cursor = id + 1;
        let (model, has_mesh) = (model.to_string(), true);
        let body_kind = match &body {
            Some(BodySpec::Ball { .. }) => Some(BodyKind::Dynamic),
            Some(BodySpec::Box { .. }) => Some(BodyKind::Static),
            None => None,
        };
        view.pending_spawns.insert(
            id,
            EntityView {
                id,
                name: name.to_string(),
                model,
                has_mesh,
                position: Some(position),
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: Some(scale),
                body_kind,
                ..Default::default()
            },
        );
        id
    };

    let entity = EntityId::from_raw(id);
    let mut data = EntityData::new(entity);
    let mut transform = component("core.transform");
    set_field(&mut transform, "position", vec3(position));
    set_field(&mut transform, "scale", vec3(scale));
    data.components.push(transform);
    let mut global = component("core.global_transform");
    set_field(&mut global, "position", vec3(position));
    set_field(&mut global, "scale", vec3(scale));
    data.components.push(global);
    let mut name_component = component("core.name");
    set_field(
        &mut name_component,
        "value",
        FieldValue::String(name.to_string()),
    );
    data.components.push(name_component);
    let mut mesh = component("render.mesh");
    set_field(&mut mesh, "model", FieldValue::String(model.to_string()));
    data.components.push(mesh);
    if let Some(body) = body {
        let mut physics = component("physics.body");
        match body {
            BodySpec::Ball { radius } => {
                set_field(
                    &mut physics,
                    "kind",
                    FieldValue::String(BODY_KIND_DYNAMIC.to_string()),
                );
                set_field(
                    &mut physics,
                    "shape",
                    FieldValue::String(SHAPE_BALL.to_string()),
                );
                set_field(&mut physics, "radius", FieldValue::F64(f64::from(radius)));
            }
            BodySpec::Box { half_extents } => {
                set_field(
                    &mut physics,
                    "kind",
                    FieldValue::String(BODY_KIND_STATIC.to_string()),
                );
                set_field(
                    &mut physics,
                    "shape",
                    FieldValue::String(SHAPE_CUBOID.to_string()),
                );
                set_field(&mut physics, "half_extents", vec3(half_extents));
            }
        }
        data.components.push(physics);
    }
    commands.borrow_mut().push(Command::Spawn { data });
    Some(id)
}

fn spawn_entity_at(
    view: &View,
    commands: &Commands,
    name: &str,
    model: &str,
    position: [f32; 3],
) -> i64 {
    spawn_entity(view, commands, name, model, position, [1.0; 3], None).map_or(0, |id| id as i64)
}
pub(super) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    _self_id: u64,
) -> Result<(), String> {
    let globals = lua.globals();
    let spawn_view = Rc::clone(view);
    let spawn_commands = Rc::clone(commands);
    globals
        .set(
            "spawn_entity",
            lua.create_function(
                move |_, (_ctx, name, model): (mlua::Value, String, String)| {
                    Ok(spawn_entity_at(
                        &spawn_view,
                        &spawn_commands,
                        &name,
                        &model,
                        [0.0; 3],
                    ))
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let spawn_at_view = Rc::clone(view);
    let spawn_at_commands = Rc::clone(commands);
    globals
        .set(
            "spawn_entity_at",
            lua.create_function(
                move |_,
                      (_ctx, name, model, x, y, z): (
                    mlua::Value,
                    String,
                    String,
                    f32,
                    f32,
                    f32,
                )| {
                    Ok(spawn_entity_at(
                        &spawn_at_view,
                        &spawn_at_commands,
                        &name,
                        &model,
                        [x, y, z],
                    ))
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let ball_view = Rc::clone(view);
    let ball_commands = Rc::clone(commands);
    globals
        .set(
            "spawn_ball",
            lua
                .create_function(
                    move |_,
                          (_ctx, name, radius, x, y, z): (
                        mlua::Value,
                        String,
                        f32,
                        f32,
                        f32,
                        f32,
                    )| {
                        Ok(spawn_entity(
                            &ball_view,
                            &ball_commands,
                            &name,
                            MODEL_SPHERE,
                            [x, y, z],
                            [radius * 2.0; 3],
                            Some(BodySpec::Ball { radius }),
                        )
                        .map_or(0, |id| id as i64))
                    },
                )
                .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let box_view = Rc::clone(view);
    let box_commands = Rc::clone(commands);
    globals
        .set(
            "spawn_static_box",
            lua.create_function(
                move |_,
                      (_ctx, name, hx, hy, hz, x, y, z): (
                    mlua::Value,
                    String,
                    f32,
                    f32,
                    f32,
                    f32,
                    f32,
                    f32,
                )| {
                    Ok(spawn_entity(
                        &box_view,
                        &box_commands,
                        &name,
                        MODEL_CUBE,
                        [x, y, z],
                        [hx * 2.0, hy * 2.0, hz * 2.0],
                        Some(BodySpec::Box {
                            half_extents: [hx, hy, hz],
                        }),
                    )
                    .map_or(0, |id| id as i64))
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    Ok(())
}
