//! 粒子脚本接口，控制发射开关、速率与一次性爆发。
//!
//! 设置经帧末 `SetField` 命令提交，爆发请求暂存到 `ScriptView`，由宿主在粒子推进前取走。
//! 未挂载 `particle.emitter` 时静默跳过。同帧 `xgc.add` 补上的组件要到下一帧的快照才可见。

use std::rc::Rc;

use mlua::Lua;
use xgc_base::EntityId;
use xgc_world::{Component, ParticleEmitter, Value as FieldValue};

use crate::engine_api::{push_set, Commands, View};

fn raw_id(id: i64) -> Option<u64> {
    // 0 是合法实体 ID，负数表示缺失。
    (id >= 0).then_some(id as u64)
}

fn has_emitter(view: &View, id: u64) -> bool {
    view.borrow()
        .entity(id)
        .is_some_and(|entity| entity.has_particle)
}

pub(crate) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    _self_id: u64,
) -> Result<(), String> {
    let emitting_view = Rc::clone(view);
    lua.globals()
        .set(
            "particle_emitting",
            lua.create_function(move |_, (_ctx, id): (mlua::Value, i64)| {
                Ok(raw_id(id).is_some_and(|id| {
                    emitting_view
                        .borrow()
                        .entity(id)
                        .is_some_and(|entity| entity.has_particle && entity.particle_emitting)
                }))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let emitting_commands = Rc::clone(commands);
    let emitting_view = Rc::clone(view);
    lua.globals()
        .set(
            "set_particle_emitting",
            lua.create_function(move |_, (_ctx, id, on): (mlua::Value, i64, bool)| {
                let Some(id) = raw_id(id) else {
                    return Ok(());
                };
                if !has_emitter(&emitting_view, id) {
                    return Ok(());
                }
                let value = FieldValue::Bool(on);
                emitting_view
                    .borrow_mut()
                    .stage_field(id, ParticleEmitter::ID, "emitting", &value);
                push_set(
                    &emitting_commands,
                    id,
                    ParticleEmitter::ID,
                    "emitting",
                    value,
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let rate_commands = Rc::clone(commands);
    let rate_view = Rc::clone(view);
    lua.globals()
        .set(
            "set_particle_rate",
            lua.create_function(move |_, (_ctx, id, rate): (mlua::Value, i64, f64)| {
                let Some(id) = raw_id(id) else {
                    return Ok(());
                };
                if !has_emitter(&rate_view, id) {
                    return Ok(());
                }
                // 发射器配置把速率钳在 [0, 1e5]；非有限值按 0 处理，
                // 否则 NaN 会污染模拟并让整帧粒子状态不可恢复。
                let rate = if rate.is_finite() {
                    rate.clamp(0.0, 100_000.0) as f32
                } else {
                    0.0
                };
                push_set(
                    &rate_commands,
                    id,
                    ParticleEmitter::ID,
                    "rate",
                    FieldValue::F64(f64::from(rate)),
                );
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let burst_view = Rc::clone(view);
    lua.globals()
        .set(
            "particle_burst",
            lua.create_function(move |_, (_ctx, id, count): (mlua::Value, i64, i64)| {
                let Some(id) = raw_id(id) else {
                    return Ok(());
                };
                let Some(count) = u32::try_from(count).ok().filter(|count| *count > 0) else {
                    return Ok(());
                };
                if !has_emitter(&burst_view, id) {
                    return Ok(());
                }
                burst_view
                    .borrow_mut()
                    .particle_bursts
                    .push((EntityId::from_raw(id), count));
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    Ok(())
}
