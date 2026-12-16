//! 角色控制器脚本 API：`character_simple_move` / `character_move` / `character_jump` / 读数。
//!
//! 写操作全部走命令或场景队列：`character_simple_move` 只写 `Velocity.linear` 的水平
//! 两轴，竖直分量保留（重力由物理侧维护）；`character_jump` 写 `CharacterController`
//! 的起跳请求，真正的离地发生在下一次 KCC 移动；旧 `character_move` 的语义是「按米
//! 一次性位移、不施加重力」，所以走世界瞬态位移队列，由下一 KCC 固定步直接消费。
//!
//! 读数来自每帧快照 `ScriptView`，所以同一帧内先写再读仍是上一固定步结束时的值——
//! 与 XGC 其余脚本 API 的「读帧首快照、写队列、下一帧生效」时序一致；与旧端的差别
//! 在迁移说明里写明。

use std::rc::Rc;

use mlua::{Lua, Value as LuaValue};
use xgc_base::EntityId;
use xgc_world::{CharacterController, Command, Component, Velocity};

use crate::engine_api::{push_set, vector_table, Commands, View};

/// 只有角色控制器自己托管的实体（有 `physics.character` 且没有 `physics.body`）才按
/// 旧端角色状态读写。带刚体的组合实体会走动态体路径，若还往 `Velocity` 写角色输入
/// 会真的推动刚体，产生旧端不存在的物理副作用。
fn is_character(view: &crate::view::ScriptView, self_id: u64) -> bool {
    view.entity(self_id)
        .is_some_and(|entity| entity.has_character && !entity.has_physics)
}

fn finite_vec3(values: [f32; 3]) -> bool {
    values.iter().all(|value| value.is_finite())
}

/// 旧场景里的 Player 只有 `physics.character`，没有 `core.velocity`；旧引擎会在第一次
/// 移动时补运动状态。同一帧第二次写会看到旧快照仍没有 Velocity，先查队列去重，
/// 避免重复 `AddComponent` 让整条计划变无效。
fn ensure_velocity(commands: &Commands, has_velocity: bool, self_id: u64) -> mlua::Result<()> {
    if has_velocity {
        return Ok(());
    }
    let pending_add = commands.borrow().iter().any(|command| {
        matches!(
            command,
            Command::AddComponent { entity, component }
                if *entity == EntityId::from_raw(self_id) && component.component == Velocity::ID
        )
    });
    if !pending_add {
        let component = crate::component_data::default_component("core.velocity")?;
        commands.borrow_mut().push(Command::AddComponent {
            entity: EntityId::from_raw(self_id),
            component,
        });
    }
    Ok(())
}

pub(crate) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    self_id: u64,
) -> Result<(), String> {
    let globals = lua.globals();

    let axis_view = Rc::clone(view);
    globals
        .set(
            "axis",
            lua.create_function(move |_, (_ctx, name): (LuaValue, String)| {
                Ok(axis_view.borrow().axes.get(&name).copied().unwrap_or(0.0))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let grounded_view = Rc::clone(view);
    globals
        .set(
            "character_is_grounded",
            lua.create_function(move |_, _ctx: LuaValue| {
                let view = grounded_view.borrow();
                Ok(is_character(&view, self_id)
                    && view.entity(self_id).is_some_and(|entity| entity.grounded))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let normal_view = Rc::clone(view);
    globals
        .set(
            "character_ground_normal",
            lua.create_function(move |lua, _ctx: LuaValue| {
                let view = normal_view.borrow();
                let normal = view
                    .entity(self_id)
                    .filter(|entity| entity.has_character && !entity.has_physics)
                    .map(|entity| entity.ground_normal)
                    .filter(|normal| finite_vec3(*normal))
                    .unwrap_or([0.0, 1.0, 0.0]);
                vector_table(lua, normal)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let sliding_view = Rc::clone(view);
    globals
        .set(
            "character_is_sliding",
            lua.create_function(move |_, _ctx: LuaValue| {
                let view = sliding_view.borrow();
                Ok(is_character(&view, self_id)
                    && view
                        .entity(self_id)
                        .is_some_and(|entity| entity.sliding_down_slope))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let velocity_view = Rc::clone(view);
    globals
        .set(
            "character_velocity",
            lua.create_function(move |lua, _ctx: LuaValue| {
                let view = velocity_view.borrow();
                let velocity = if is_character(&view, self_id) {
                    view.entity(self_id)
                        .map(|entity| entity.velocity)
                        .unwrap_or([0.0, 0.0, 0.0])
                } else {
                    [0.0, 0.0, 0.0]
                };
                vector_table(lua, velocity)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let move_commands = Rc::clone(commands);
    let move_view = Rc::clone(view);
    globals
        .set(
            "character_simple_move",
            lua.create_function(move |_, (_ctx, x, y, z): (LuaValue, f32, f32, f32)| {
                // 旧端签名是 `(ctx, vx, vy, vz)`，但 `vy` 被忽略：竖直方向
                // 只由重力 / 跳跃维护。这里保留参数位以避免脚本调用错位。
                let _ = y;
                if !x.is_finite() || !z.is_finite() {
                    return Ok(());
                }
                let current = move_view.borrow().entity(self_id).and_then(|entity| {
                    (entity.has_character && !entity.has_physics)
                        .then_some((entity.has_velocity, entity.velocity[1]))
                });
                let Some((has_velocity, current_y)) = current else {
                    return Ok(());
                };
                ensure_velocity(&move_commands, has_velocity, self_id)?;
                push_set(
                    &move_commands,
                    self_id,
                    Velocity::ID,
                    "linear",
                    xgc_world::Value::Vec3([f64::from(x), f64::from(current_y), f64::from(z)]),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_velocity_commands = Rc::clone(commands);
    let set_velocity_view = Rc::clone(view);
    globals
        .set(
            "character_set_velocity",
            lua.create_function(move |_, (_ctx, x, y, z): (LuaValue, f32, f32, f32)| {
                let linear = [x, y, z];
                if !finite_vec3(linear) {
                    return Ok(());
                }
                let has_velocity = {
                    let view = set_velocity_view.borrow();
                    if !is_character(&view, self_id) {
                        return Ok(());
                    }
                    view.entity(self_id)
                        .is_some_and(|entity| entity.has_velocity)
                };
                ensure_velocity(&set_velocity_commands, has_velocity, self_id)?;
                // 旧端 `character_set_velocity` 把三轴原样写进角色状态，不立即移动；
                // XGC 写 `Velocity.linear`，由下一物理固定步的 KCC 消费。
                push_set(
                    &set_velocity_commands,
                    self_id,
                    Velocity::ID,
                    "linear",
                    xgc_world::Value::Vec3([
                        f64::from(linear[0]),
                        f64::from(linear[1]),
                        f64::from(linear[2]),
                    ]),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let character_move_commands = Rc::clone(commands);
    let character_move_view = Rc::clone(view);
    globals
        .set(
            "character_move",
            lua.create_function(move |_, (_ctx, x, y, z): (LuaValue, f32, f32, f32)| {
                let displacement = [x, y, z];
                if !finite_vec3(displacement) {
                    return Ok(());
                }
                let has_velocity = {
                    let view = character_move_view.borrow();
                    if !is_character(&view, self_id) {
                        return Ok(());
                    }
                    view.entity(self_id)
                        .is_some_and(|entity| entity.has_velocity)
                };
                ensure_velocity(&character_move_commands, has_velocity, self_id)?;
                character_move_view
                    .borrow_mut()
                    .character_moves
                    .push((EntityId::from_raw(self_id), displacement));
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let jump_commands = Rc::clone(commands);
    let jump_view = Rc::clone(view);
    globals
        .set(
            "character_jump",
            lua.create_function(move |_, (_ctx, speed): (LuaValue, f32)| {
                let grounded = {
                    let view = jump_view.borrow();
                    is_character(&view, self_id)
                        && view.entity(self_id).is_some_and(|entity| entity.grounded)
                };
                if !grounded {
                    return Ok(false);
                }
                // 与旧端 `velocity.y = speed.max(0.0)` 同口径：负值 / NaN 归零，
                // +inf 原样保留（旧端同样没有有限值拦截）。
                let speed = speed.max(0.0);
                push_set(
                    &jump_commands,
                    self_id,
                    CharacterController::ID,
                    "jump_velocity",
                    xgc_world::Value::F64(f64::from(speed)),
                );
                push_set(
                    &jump_commands,
                    self_id,
                    CharacterController::ID,
                    "jump",
                    xgc_world::Value::Bool(true),
                );
                Ok(true)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    Ok(())
}
