//! 脚本切换场景时的路径比较与帧末请求。

use std::rc::Rc;

use mlua::{Lua, Value};
use xgc_base::scene_catalog::SceneCatalog;

use crate::engine_api::View;

#[derive(Clone, Debug)]
pub(crate) struct SceneContext {
    catalog: Rc<SceneCatalog>,
    current: String,
    index: Option<usize>,
}

impl SceneContext {
    pub(crate) fn new(catalog: Rc<SceneCatalog>, current: String) -> Self {
        let index = catalog
            .build_order
            .iter()
            .position(|path| same_scene_path(path, &current));
        Self {
            catalog,
            current,
            index,
        }
    }

    pub(crate) fn with_current(&self, current: String) -> Self {
        Self::new(Rc::clone(&self.catalog), current)
    }

    pub(crate) fn current(&self) -> &str {
        &self.current
    }
}

/// 比较关卡路径时忽略首尾空白，正反斜线等价。
pub fn same_scene_path(a: &str, b: &str) -> bool {
    // 这里只比较关卡下标所用的名称。宿主装载时还会校验项目路径并折叠路径段。
    let a = a.trim().as_bytes();
    let b = b.trim().as_bytes();
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(&a, &b)| a == b || (matches!(a, b'/' | b'\\') && matches!(b, b'/' | b'\\')))
}

pub(crate) fn register(lua: &Lua, view: &View) -> mlua::Result<()> {
    let globals = lua.globals();
    let state = Rc::clone(view);
    globals.set(
        "current_language",
        lua.create_function(move |_, _ctx: Value| Ok(state.borrow().language.code()))?,
    )?;
    let state = Rc::clone(view);
    globals.set(
        "current_scene",
        lua.create_function(move |lua, _ctx: Value| {
            let state = state.borrow();
            lua.create_string(state.scene.as_ref().map_or("", SceneContext::current))
        })?,
    )?;

    let state = Rc::clone(view);
    globals.set(
        "load_scene",
        lua.create_function(move |_, (_ctx, path): (Value, String)| {
            state.borrow_mut().request_scene(path);
            Ok(())
        })?,
    )?;

    let state = Rc::clone(view);
    globals.set(
        "scene_count",
        lua.create_function(move |_, _ctx: Value| {
            Ok(state
                .borrow()
                .scene
                .as_ref()
                .map_or(0, |scene| scene.catalog.build_order.len()))
        })?,
    )?;

    let state = Rc::clone(view);
    globals.set(
        "scene_index",
        lua.create_function(move |_, _ctx: Value| {
            Ok(state.borrow().scene.as_ref().and_then(|scene| scene.index))
        })?,
    )?;

    let state = Rc::clone(view);
    globals.set(
        "load_scene_at",
        lua.create_function(move |_, (_ctx, index): (Value, i64)| {
            let mut state = state.borrow_mut();
            let order = state
                .scene
                .as_ref()
                .map_or(&[][..], |scene| scene.catalog.build_order.as_slice());
            let count = order.len();
            if let Some(path) = usize::try_from(index)
                .ok()
                .and_then(|index| order.get(index))
            {
                let path = path.clone();
                state.request_scene(path);
            } else if index < 0 {
                eprintln!("script: load_scene_at({index}) 失败：关卡下标不能为负");
            } else if count == 0 {
                eprintln!("script: load_scene_at({index}) 失败：这次运行没有关卡顺序");
            } else {
                eprintln!(
                    "script: load_scene_at({index}) 越界：清单里只有 {count} 关（下标 0..{count}）"
                );
            }
            Ok(())
        })?,
    )
}
