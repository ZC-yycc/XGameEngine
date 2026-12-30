//! 脚本请求在宿主确认本步执行成功后统一消费。一个场景同时只有一个镜头控制者。
use crate::engine_api::View;
use mlua::{Lua, Value};
use std::rc::Rc;
use xgc_base::EntityId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutsceneRequest {
    Play(EntityId),
    Skip,
}

#[derive(Clone, Debug)]
pub struct CutsceneStatus {
    pub id: EntityId,
    pub frame: u32,
    pub finished: bool,
    pub skipped: bool,
    pub events: Vec<String>,
}
pub(crate) fn register(lua: &Lua, view: &View) -> Result<(), String> {
    bind(lua, view).map_err(|e| e.to_string())
}
fn bind(lua: &Lua, view: &View) -> mlua::Result<()> {
    let play = Rc::clone(view);
    lua.globals().set(
        "play_cutscene",
        lua.create_function(move |_, (_, id): (Value, u64)| {
            let mut v = play.borrow_mut();
            if v.in_paused_update
                || v.game_paused
                || v.cutscene_request.is_some()
                || v.cutscene.as_ref().is_some_and(|s| !s.finished)
            {
                return Ok(false);
            }
            v.cutscene_request = Some(CutsceneRequest::Play(EntityId::from_raw(id)));
            Ok(true)
        })?,
    )?;
    let skip = Rc::clone(view);
    lua.globals().set(
        "skip_cutscene",
        lua.create_function(move |_, _: Value| {
            let mut v = skip.borrow_mut();
            if v.in_paused_update
                || v.game_paused
                || v.cutscene_request.is_some()
                || v.cutscene.as_ref().is_none_or(|s| s.finished)
            {
                return Ok(false);
            }
            v.cutscene_request = Some(CutsceneRequest::Skip);
            Ok(true)
        })?,
    )?;
    let status = Rc::clone(view);
    lua.globals().set(
        "cutscene_status",
        lua.create_function(move |lua, _: Value| {
            let v = status.borrow();
            let s = v.cutscene.as_deref().filter(|_| !v.in_paused_update);
            let r = lua.create_table()?;
            let pending = match v.cutscene_request {
                Some(CutsceneRequest::Play(id)) => Some(id),
                _ => None,
            };
            r.set("id", s.map(|s| s.id).or(pending).map(|id| id.raw()))?;
            r.set(
                "playing",
                pending.is_some() || s.is_some_and(|s| !s.finished),
            )?;
            r.set("frame", s.map_or(-1, |s| i64::from(s.frame)))?;
            r.set("finished", s.is_some_and(|s| s.finished))?;
            r.set("skipped", s.is_some_and(|s| s.skipped))?;
            let events = lua.create_table()?;
            if let Some(s) = s {
                for (i, e) in s.events.iter().enumerate() {
                    events.raw_set(i + 1, e.as_str())?;
                }
            }
            r.set("events", events)?;
            Ok(r)
        })?,
    )?;
    Ok(())
}
