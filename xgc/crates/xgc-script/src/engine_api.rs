//! 旧引擎公开脚本 API：`update(ctx)` + `rot/set_rot/delta` 等。
//!
//! 只读数据来自每帧快照 `ScriptView`，写操作一律进命令队列。

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, Table};
use xgc_base::EntityId;
use xgc_world::{
    AnimationLayers, AnimationState, Animator, BodyKind, Command, Component, Transform,
    Value as FieldValue, Velocity,
};

use crate::rotation::{euler_to_quat, quat_to_euler};
use crate::view::ScriptView;

/// 脚本 API 的颜色参数是 **sRGB 0..1**（美术 / CSS 的直觉：`0.5` 就是中灰），
/// UI 组件里存的是**线性**值。这一处是唯一入口转换点，与旧引擎
/// `xgame-script/src/ui_ctx.rs` 的 `color_srgb` 同一套公式与阈值。
///
/// 少了这一步，脚本给的颜色会被当成线性值再经 sRGB 目标编码一次：
/// HUD 血条 `(0.86, 0.33, 0.28)` 会从旧端的 `#DC5347` 变成 `#EF9A90`。
pub(crate) fn srgb_to_linear(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) type Commands = Rc<RefCell<Vec<Command>>>;
pub(crate) type View = Rc<RefCell<ScriptView>>;

pub(crate) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    self_id: u64,
) -> Result<(), String> {
    let globals = lua.globals();
    let delta_view = Rc::clone(view);
    globals
        .set(
            "delta",
            lua.create_function(move |_, _ctx: mlua::Value| Ok(delta_view.borrow().delta))
                .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    let time_view = Rc::clone(view);
    globals
        .set(
            "time",
            lua.create_function(move |_, _ctx: mlua::Value| Ok(time_view.borrow().time))
                .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    globals
        .set(
            "self_id",
            lua.create_function(move |_, _ctx: mlua::Value| Ok(self_id))
                .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let id_view = Rc::clone(view);
    globals
        .set(
            "entity_id",
            lua.create_function(move |_, (_ctx, name): (mlua::Value, String)| {
                Ok(id_view
                    .borrow()
                    .by_name(&name)
                    .map(|entity| entity.id)
                    .unwrap_or(0))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let pos_view = Rc::clone(view);
    globals
        .set(
            "entity_pos",
            lua.create_function(move |lua, (_ctx, id): (mlua::Value, i64)| {
                let position = pos_view
                    .borrow_mut()
                    .world_position(id.max(0) as u64)
                    .unwrap_or_default();
                vector_table(lua, position)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_pos_commands = Rc::clone(commands);
    let set_pos_view = Rc::clone(view);
    globals
        .set(
            "set_pos",
            lua.create_function(move |_, (_ctx, x, y, z): (mlua::Value, f32, f32, f32)| {
                let mut view = set_pos_view.borrow_mut();
                let local = view.local_position(self_id, [x, y, z]);
                push_transform(
                    &set_pos_commands,
                    &mut view,
                    self_id,
                    "position",
                    FieldValue::Vec3(local.map(f64::from)),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let rot_view = Rc::clone(view);
    globals
        .set(
            "rot",
            lua.create_function(move |lua, _ctx: mlua::Value| {
                let view = rot_view.borrow();
                let rotation = view
                    .entity(self_id)
                    .map(|entity| entity.rotation)
                    .unwrap_or([0.0, 0.0, 0.0, 1.0]);
                vector_table(lua, quat_to_euler(rotation))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_rot_commands = Rc::clone(commands);
    let set_rot_view = Rc::clone(view);
    globals
        .set(
            "set_rot",
            lua.create_function(move |_, (_ctx, x, y, z): (mlua::Value, f32, f32, f32)| {
                let rotation = euler_to_quat([x, y, z]);
                push_transform(
                    &set_rot_commands,
                    &mut set_rot_view.borrow_mut(),
                    self_id,
                    "rotation",
                    FieldValue::Quat(rotation.map(f64::from)),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    crate::camera_api::register(lua, commands, view, self_id).map_err(|err| err.to_string())?;

    let velocity_view = Rc::clone(view);
    globals
        .set(
            "velocity",
            lua.create_function(move |lua, (_ctx, id): (mlua::Value, u64)| {
                let view = velocity_view.borrow();
                let entity = view
                    .entity(id)
                    .ok_or_else(|| mlua::Error::RuntimeError(format!("实体 {id} 不存在")))?;
                vector_table(lua, entity.velocity)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_velocity_commands = Rc::clone(commands);
    let set_velocity_view = Rc::clone(view);
    globals
        .set(
            "set_velocity",
            lua.create_function(
                move |_, (_ctx, id, x, y, z): (mlua::Value, u64, f32, f32, f32)| {
                    let mut view = set_velocity_view.borrow_mut();
                    match view.entity(id).and_then(|row| row.body_kind) {
                        Some(BodyKind::Static) => {}
                        Some(_) => {
                            let linear = [x, y, z];
                            if !linear.iter().all(|value| value.is_finite()) {
                                return Ok(());
                            }
                            // 同一钩子通过 velocity 可读回命令，固定步之后由后端回写结果。
                            view.entity_mut(id).expect("已找到刚体").velocity = linear;
                            view.body_velocities.push((EntityId::from_raw(id), linear));
                        }
                        None => push_set(
                            &set_velocity_commands,
                            id,
                            Velocity::ID,
                            "linear",
                            FieldValue::Vec3([f64::from(x), f64::from(y), f64::from(z)]),
                        ),
                    }
                    Ok(())
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let anim_commands = Rc::clone(commands);
    let anim_view = Rc::clone(view);
    globals
        .set(
            "set_anim_param",
            lua.create_function(move |_, (_ctx, name, value): (mlua::Value, String, f32)| {
                if !value.is_finite() {
                    return Ok(());
                }
                let mut view = anim_view.borrow_mut();
                let Some(parameters) = view
                    .entity_mut(self_id)
                    .and_then(|entity| entity.anim_parameters.as_mut())
                else {
                    return Ok(());
                };
                // 事件钩子运行前宿主会取走 update 的命令。把待结算的值留在本帧视图，
                // 后续钩子写新参数时才不会用帧首快照覆盖前一笔。
                let FieldValue::Map(entries) = parameters else {
                    return Ok(());
                };
                entries.insert(name, FieldValue::F64(f64::from(value)));
                push_set(
                    &anim_commands,
                    self_id,
                    AnimationState::ID,
                    "parameters",
                    parameters.clone(),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let additive_commands = Rc::clone(commands);
    globals
        .set(
            "set_anim_additive_weight",
            lua.create_function(move |_, (_ctx, weight): (mlua::Value, f32)| {
                // 旧端把权重钳在 [0,1]；NaN / ±inf 直接忽略，不许一次坏值污染姿势。
                let weight = if weight.is_finite() {
                    weight.clamp(0.0, 1.0)
                } else {
                    return Ok(());
                };
                push_set(
                    &additive_commands,
                    self_id,
                    Animator::ID,
                    "additive_weight",
                    FieldValue::F64(f64::from(weight)),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    // 基础层 / 叠加层 / 层栈剪辑控制：旧端直接写运行时 `Animator`，没挂组件静默 no-op。
    // XGC 写入走 `SetField` 命令，动画系统在本步宿主之后读取，当帧生效。
    let clip_view = Rc::clone(view);
    let clip_commands = Rc::clone(commands);
    globals
        .set(
            "set_anim_clip",
            lua.create_function(move |_, (_ctx, clip): (mlua::Value, String)| {
                if clip_view
                    .borrow()
                    .entity(self_id)
                    .is_some_and(|row| row.has_animator)
                {
                    push_set(
                        &clip_commands,
                        self_id,
                        Animator::ID,
                        "clip",
                        FieldValue::String(clip),
                    );
                }
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let speed_view = Rc::clone(view);
    let speed_commands = Rc::clone(commands);
    globals
        .set(
            "set_anim_speed",
            lua.create_function(move |_, (_ctx, speed): (mlua::Value, f32)| {
                if !speed.is_finite() {
                    return Ok(());
                }
                if speed_view
                    .borrow()
                    .entity(self_id)
                    .is_some_and(|row| row.has_animator)
                {
                    push_set(
                        &speed_commands,
                        self_id,
                        Animator::ID,
                        "speed",
                        FieldValue::F64(f64::from(speed.clamp(0.0, 100.0))),
                    );
                }
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let looping_view = Rc::clone(view);
    let looping_commands = Rc::clone(commands);
    globals
        .set(
            "set_anim_looping",
            lua.create_function(move |_, (_ctx, looping): (mlua::Value, bool)| {
                if looping_view
                    .borrow()
                    .entity(self_id)
                    .is_some_and(|row| row.has_animator)
                {
                    push_set(
                        &looping_commands,
                        self_id,
                        Animator::ID,
                        "looping",
                        FieldValue::Bool(looping),
                    );
                }
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let fade_view = Rc::clone(view);
    let fade_commands = Rc::clone(commands);
    globals
        .set(
            "set_anim_fade_time",
            lua.create_function(move |_, (_ctx, seconds): (mlua::Value, f32)| {
                if !seconds.is_finite() {
                    return Ok(());
                }
                if fade_view
                    .borrow()
                    .entity(self_id)
                    .is_some_and(|row| row.has_animator)
                {
                    push_set(
                        &fade_commands,
                        self_id,
                        Animator::ID,
                        "fade_time",
                        FieldValue::F64(f64::from(seconds.clamp(0.0, 10.0))),
                    );
                }
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let additive_clip_view = Rc::clone(view);
    let additive_clip_commands = Rc::clone(commands);
    globals
        .set(
            "set_anim_additive_clip",
            lua.create_function(move |_, (_ctx, clip): (mlua::Value, String)| {
                if additive_clip_view
                    .borrow()
                    .entity(self_id)
                    .is_some_and(|row| row.has_additive)
                {
                    push_set(
                        &additive_clip_commands,
                        self_id,
                        Animator::ID,
                        "additive_clip",
                        FieldValue::String(clip),
                    );
                }
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let layer_clip_commands = Rc::clone(commands);
    let layer_clip_view = Rc::clone(view);
    globals
        .set(
            "set_anim_layer_clip",
            lua.create_function(
                move |_, (_ctx, layer, clip): (mlua::Value, String, String)| {
                    let mut view = layer_clip_view.borrow_mut();
                    // 旧端层栈挂在 `Animator` 下；只有层组件、没有 Animator 的实体
                    // 在旧脚本里改不动任何层，保持同一判据。
                    if !view.entity(self_id).is_some_and(|row| row.has_animator) {
                        return Ok(());
                    }
                    edit_animation_layer(
                        &layer_clip_commands,
                        &mut view,
                        self_id,
                        &layer,
                        |fields| {
                            *fields.get_mut("clip")? = FieldValue::String(clip);
                            Some(())
                        },
                    );
                    Ok(())
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    crate::audio_api::register(lua, view).map_err(|err| err.to_string())?;
    crate::scene_api::register(lua, view).map_err(|err| err.to_string())?;

    // 混合层：脚本读当前层栈 → 改权重 / 参数 → 写回组件。命令在宿主阶段结算，
    // `animation_layers` 系统排在宿主之后，所以本帧写的权重当帧生效。
    let layer_weight_commands = Rc::clone(commands);
    let layer_weight_view = Rc::clone(view);
    globals
        .set(
            "set_anim_layer_weight",
            lua.create_function(
                move |_, (_ctx, layer, weight): (mlua::Value, String, f32)| {
                    if !weight.is_finite() {
                        return Ok(());
                    }
                    edit_animation_layer(
                        &layer_weight_commands,
                        &mut layer_weight_view.borrow_mut(),
                        self_id,
                        &layer,
                        |fields| {
                            *fields.get_mut("weight")? =
                                FieldValue::F64(f64::from(weight.clamp(0.0, 1.0)));
                            Some(())
                        },
                    );
                    Ok(())
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let layer_param_commands = Rc::clone(commands);
    let layer_param_view = Rc::clone(view);
    globals
        .set(
            "set_anim_layer_param",
            lua.create_function(
                move |_, (_ctx, layer, name, value): (mlua::Value, String, String, f32)| {
                    if !value.is_finite() {
                        return Ok(());
                    }
                    edit_animation_layer(
                        &layer_param_commands,
                        &mut layer_param_view.borrow_mut(),
                        self_id,
                        &layer,
                        |fields| {
                            // 层机器关闭时没有转移条件消费这些参数。
                            let FieldValue::Enum { variant, .. } = fields.get("machine")? else {
                                return None;
                            };
                            if variant != "Enabled" {
                                return None;
                            }
                            let FieldValue::Map(parameters) = fields.get_mut("parameters")? else {
                                return None;
                            };
                            parameters.insert(name, FieldValue::F64(f64::from(value)));
                            Some(())
                        },
                    );
                    Ok(())
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    crate::ui_api::register(lua, commands, view)?;
    type ReadAction = fn(&crate::view::ActionState) -> bool;
    let action_fields: [(&str, ReadAction); 3] = [
        ("action_down", |state| state.down),
        ("action_pressed", |state| state.pressed),
        ("action_released", |state| state.released),
    ];
    for (name, read) in action_fields {
        let view = Rc::clone(view);
        globals
            .set(
                name,
                lua.create_function(move |_, (_ctx, name): (mlua::Value, String)| {
                    Ok(view.borrow().actions.get(&name).is_some_and(read))
                })
                .map_err(|err| err.to_string())?,
            )
            .map_err(|err| err.to_string())?;
    }

    // `pos(ctx)` 与 `log(ctx, msg)` 是旧脚本最常用的两个全局函数；`xgc.pos`
    // 不存在，别把新 API 的命名习惯带进来。
    let pos_view = Rc::clone(view);
    globals
        .set(
            "pos",
            lua.create_function(move |lua, _ctx: mlua::Value| {
                let position = pos_view
                    .borrow_mut()
                    .world_position(self_id)
                    .unwrap_or_default();
                vector_table(lua, position)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    globals
        .set(
            "log",
            lua.create_function(|lua, (_ctx, message): (mlua::Value, mlua::String)| {
                crate::sandbox::log(lua, message)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    // `entity_name(ctx, id)`：`on_collision_*` 的 `other` 是数字 ID，旧脚本靠它认对面是谁。
    // 实体已销毁 / 没有名字组件时返回空串（旧端同口径，不抛错）。
    let name_view = Rc::clone(view);
    globals
        .set(
            "entity_name",
            lua.create_function(move |_, (_ctx, id): (mlua::Value, i64)| {
                let name = name_view
                    .borrow()
                    .entity(id as u64)
                    .map(|entity| entity.name.clone())
                    .unwrap_or_default();
                Ok(name)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    crate::entity_api::register(lua, commands, view, self_id)?;
    crate::character_api::register(lua, commands, view, self_id)?;
    crate::material_api::register(lua, commands, view, self_id)?;
    crate::morph_api::register(lua, commands, view, self_id)?;
    crate::time_api::register(lua, view)?;
    crate::prefab_api::register(lua, commands, view)?;
    crate::particle_api::register(lua, commands, view, self_id)
}

pub(crate) fn vector_table(lua: &Lua, value: [f32; 3]) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.set("x", value[0])?;
    table.set("y", value[1])?;
    table.set("z", value[2])?;
    Ok(table)
}

/// 按名选第一层，沿用动态路径写入更新过的帧内视图。
fn edit_animation_layer(
    commands: &Commands,
    view: &mut ScriptView,
    id: u64,
    name: &str,
    edit: impl FnOnce(&mut std::collections::BTreeMap<String, FieldValue>) -> Option<()>,
) {
    let Some(FieldValue::List(layers)) =
        view.entity_mut(id).and_then(|row| row.anim_layers.as_mut())
    else {
        return;
    };
    let Some(fields) = layers.iter_mut().find_map(|layer| match layer {
        FieldValue::Struct(fields)
            if matches!(fields.get("name"), Some(FieldValue::String(value)) if value == name) =>
        {
            Some(fields)
        }
        _ => None,
    }) else {
        return;
    };
    if edit(fields).is_none() {
        return;
    }
    let entity = EntityId::from_raw(id);
    let updated = FieldValue::List(layers.clone());
    let mut queue = commands.borrow_mut();
    // 连续的整栈写入可以合并。遇到动态路径命令时保留它在事务中的顺序。
    if let Some(Command::SetField {
        entity: target,
        component: AnimationLayers::ID,
        field,
        value,
    }) = queue.last_mut()
    {
        if *target == entity && field == "layers" {
            *value = updated;
            return;
        }
    }
    queue.push(Command::SetField {
        entity,
        component: AnimationLayers::ID,
        field: "layers".to_string(),
        value: updated,
    });
}

pub(crate) fn push_transform(
    commands: &Commands,
    view: &mut ScriptView,
    id: u64,
    field: &str,
    value: FieldValue,
) {
    view.stage_field(id, Transform::ID, field, &value);
    push_set(commands, id, Transform::ID, field, value);
}

pub(crate) fn push_set(
    commands: &Commands,
    id: u64,
    component: xgc_world::ComponentId,
    field: &str,
    value: FieldValue,
) {
    commands.borrow_mut().push(Command::SetField {
        entity: EntityId::from_raw(id),
        component,
        field: field.to_string(),
        value,
    });
}
