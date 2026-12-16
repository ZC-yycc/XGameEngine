//! 旧脚本时间接口：`time_scale` / `set_time_scale`。
//!
//! 旧端把倍率存在 `GameClock` 上：写入当帧立即可读，下一次 tick 才影响
//! `delta` / `time` 与固定步消费。XGC 在这里沿用同一条规则——写视图、由
//! `ScriptRuntime` 在帧末提交，下一帧刷新视图时统一按倍率缩放并决定是否
//! 派发固定步钩子；非有限值忽略、合法值夹在 `[0, 100]`。

use std::rc::Rc;

use mlua::{Lua, Value};

use crate::engine_api::View;

/// 旧端 `GameClock::MAX_TIME_SCALE`；超过这个倍率没有实际用途，还会让
/// `delta` 失去时间尺度上的可调范围。
const MAX_TIME_SCALE: f32 = 100.0;

pub(crate) fn register(lua: &Lua, view: &View) -> Result<(), String> {
    let globals = lua.globals();

    let read_view = Rc::clone(view);
    globals
        .set(
            "time_scale",
            lua.create_function(move |_, _ctx: Value| Ok(read_view.borrow().time_scale()))
                .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_view = Rc::clone(view);
    globals
        .set(
            "set_time_scale",
            lua.create_function(move |_, (_ctx, scale): (Value, f32)| {
                if !scale.is_finite() {
                    return Ok(());
                }
                set_view
                    .borrow_mut()
                    .stage_time_scale(scale.clamp(0.0, MAX_TIME_SCALE));
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    Ok(())
}
