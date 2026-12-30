//! 脚本时间接口 `time_scale` / `set_time_scale`。
//!
//! 修改倍率只写入视图，供同一帧的后续脚本读取。`ScriptRuntime` 在帧末提交，
//! 下一帧刷新视图时才缩放 `delta` 和 `time` 并决定是否派发固定步钩子。
//! 忽略非有限值，其余值钳制在 `[0, 100]`。

use std::rc::Rc;

use mlua::{Lua, Value};

use crate::engine_api::View;

/// 限制单帧 `delta` 的放大倍数，避免极端倍率让时间步长失去可调范围。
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

    // 世界暂停和脚本倍率独立，恢复时必须保留暂停前的倍率。
    let pause = Rc::clone(view);
    globals
        .set(
            "game_paused",
            lua.create_function(move |_, _ctx: Value| Ok(pause.borrow().game_paused))
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    let pause = Rc::clone(view);
    globals
        .set(
            "set_game_paused",
            lua.create_function(move |_, (_ctx, paused): (Value, bool)| {
                pause.borrow_mut().game_paused = paused;
                Ok(())
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}
