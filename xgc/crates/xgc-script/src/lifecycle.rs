//! 挂载脚本按公开钩子派发，不再按另一组函数名推断生命周期。

use mlua::{IntoLuaMulti, Table, Value as LuaValue};

use super::LuaHost;

pub(super) fn has_mounted_hook(environment: &Table) -> mlua::Result<bool> {
    for name in [
        "start",
        "update",
        "fixed_update",
        "paused_update",
        "on_destroy",
        "on_collision_enter",
        "on_collision_exit",
        "on_anim_event",
    ] {
        if matches!(
            environment.raw_get::<LuaValue>(name)?,
            LuaValue::Function(_)
        ) {
            return Ok(true);
        }
    }
    Ok(false)
}

impl LuaHost {
    fn call_entity_hook<A: IntoLuaMulti>(
        &self,
        name: &str,
        args: impl FnOnce(Table) -> A,
    ) -> Result<bool, String> {
        self.with_budget(
            || format!("Lua 钩子 {name} 失败"),
            || {
                let LuaValue::Function(function) = self.environment().get::<LuaValue>(name)? else {
                    return Ok(false);
                };
                let ctx = self.lua.create_table()?;
                ctx.set("entity", self.self_id)?;
                function.call::<()>(args(ctx))?;
                Ok(true)
            },
        )
    }

    /// 顶层初始化成功后每个挂载只派发一次。
    pub fn start(&self) -> Result<bool, String> {
        if self.started.replace(true) {
            return Ok(false);
        }
        self.call_entity_hook("start", |ctx| ctx)
    }

    /// 时间步由本帧脚本上下文提供，与其他钩子共用同一倍率。
    pub fn update(&self) -> Result<bool, String> {
        self.call_entity_hook("update", |ctx| ctx)
    }

    /// 游戏暂停时只由这个钩子处理输入，避免普通移动脚本继续运行。
    pub fn paused_update(&self) -> Result<bool, String> {
        self.call_entity_hook("paused_update", |ctx| ctx)
    }

    /// `fixed_update(ctx)` 在 `update` 阶段之后派发。XGC 宿主在每个固定步依次运行两者。
    pub fn fixed_update(&self) -> Result<bool, String> {
        self.call_entity_hook("fixed_update", |ctx| ctx)
    }

    /// 销毁时世界里可能已经没有对应实体，钩子仍可读取原 VM 的自身 ID 和状态。
    pub fn destroy(&self) -> Result<bool, String> {
        self.call_entity_hook("on_destroy", |ctx| ctx)
    }

    /// `on_collision_enter(ctx, other)` / `on_collision_exit(ctx, other)`。
    ///
    /// `other` 是对面实体的数字 ID。每个接触对
    /// 双方各收一次；持续接触不刷新，只在进入 / 离开那一步各调一次。
    pub fn collision(&self, enter: bool, other: xgc_base::EntityId) -> Result<bool, String> {
        let hook = if enter {
            "on_collision_enter"
        } else {
            "on_collision_exit"
        };
        self.call_entity_hook(hook, |ctx| (ctx, other.raw() as i64))
    }

    /// `on_anim_event(ctx, name)`。
    ///
    /// 事件由 `AnimatorSystem` 在动画时钟推进后写入 `World` 的瞬态队列；宿主
    /// 阶段在动画之前，所以脚本在**下一个固定步**的 update/fixed_update 之后
    /// 收到它（一帧延迟，见 `AnimatorSystem` 文档）。
    pub fn anim_event(&self, name: &str) -> Result<bool, String> {
        self.call_entity_hook("on_anim_event", |ctx| (ctx, name))
    }
}

impl std::fmt::Debug for LuaHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LuaHost").finish_non_exhaustive()
    }
}
