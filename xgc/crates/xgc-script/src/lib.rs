//! Lua 脚本宿主：只开放安全标准库，脚本按名字加载、执行与调用。

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use mlua::{
    ChunkMode, FromLua, FromLuaMulti, Function, IntoLua, IntoLuaMulti, Lua, LuaOptions, StdLib,
    Table, Value as LuaValue,
};
use xgc_base::EntityId;
use xgc_world::{builtin_registry, Command, Transform, World};

use lua_value::{lua_to_value, value_to_lua};

mod api;
mod audio_api;
mod batch;
mod budget;
mod camera_api;
mod character_api;
mod compile;
mod component_data;
mod engine_api;
mod entity_api;
mod input_api;
mod lifecycle;
mod lua_value;
mod material_api;
mod math_api;
mod module;
mod morph_api;
mod particle_api;
mod physics_api;
mod pose;
mod prefab_api;
mod prefab_source;
mod rotation;
mod runtime;
mod sandbox;
mod save_api;
mod save_source;
mod scene_api;
mod state_api;
mod time_api;
mod ui_api;
mod ui_focus_api;
mod ui_spawn_api;
mod view;
pub use api::{mounted_lua_api, MountedLuaApi};
pub use audio_api::ScriptAudio;
pub use compile::check_source;
pub use input_api::{PadInput, RawInput, TouchInput};
pub use pose::{local_position, world_position};
pub use prefab_source::PrefabSource;
pub use rotation::{euler_to_quat, quat_to_euler};
pub use runtime::ScriptRuntime;
pub use save_source::SaveSource;
pub use scene_api::same_scene_path;
pub use view::{EntityView, ScriptView, UiElementView};

const MEMORY_LIMIT: usize = 128 * 1024 * 1024;

pub struct LuaHost {
    lua: Lua,
    world: Option<Rc<RefCell<World>>>,
    scripts: RefCell<BTreeMap<String, String>>,
    environment: RefCell<Option<Table>>,
    load_factory: Function,
    state: Option<Rc<RefCell<Table>>>,
    instruction_limit: usize,
    memory_limit: Cell<usize>,
    started: Cell<bool>,
    commands: Option<Rc<RefCell<Vec<Command>>>>,
    self_id: u64,
}

impl LuaHost {
    /// 安全沙箱：table / string / math / utf8 / coroutine；不开 io / os / package / debug。
    pub fn new() -> Result<Self, String> {
        let libs = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8 | StdLib::COROUTINE;
        let lua = Lua::new_with(libs, LuaOptions::default())
            .map_err(|err| format!("创建 Lua 运行时失败：{err}"))?;
        let load_factory =
            sandbox::configure(&lua).map_err(|err| format!("配置 Lua 安全标准库失败：{err}"))?;
        budget::install(&lua).map_err(|err| format!("设置 Lua 指令预算失败：{err}"))?;
        let host = Self {
            lua,
            world: None,
            scripts: RefCell::new(BTreeMap::new()),
            environment: RefCell::new(None),
            load_factory,
            state: None,
            instruction_limit: budget::DEFAULT_INSTRUCTION_LIMIT,
            memory_limit: Cell::new(0),
            started: Cell::new(false),
            commands: None,
            self_id: 0,
        };
        if let Err(err) = host.set_memory_limit(MEMORY_LIMIT) {
            // 外部分配器可能不支持限额，保留 VM 并让宿主能看到警告。
            eprintln!("script: {err}");
        }
        Ok(host)
    }

    /// 脚本只产生命令；由调用方在帧末 plan / apply，保证事务边界。
    pub fn with_commands(commands: Rc<RefCell<Vec<Command>>>) -> Result<Self, String> {
        let mut host = Self::new()?;
        host.register_commands(&commands, None)?;
        host.commands = Some(commands);
        Ok(host)
    }

    pub fn with_commands_and_view(
        commands: Rc<RefCell<Vec<Command>>>,
        view: Rc<RefCell<ScriptView>>,
        self_id: u64,
    ) -> Result<Self, String> {
        let mut host = Self::new()?;
        host.register_mounted(commands, view, self_id)?;
        Ok(host)
    }

    fn register_mounted(
        &mut self,
        commands: Rc<RefCell<Vec<Command>>>,
        view: Rc<RefCell<ScriptView>>,
        self_id: u64,
    ) -> Result<(), String> {
        self.register_commands(&commands, Some(Rc::clone(&view)))?;
        math_api::register(&self.lua).map_err(|err| format!("注册 Lua 数学函数失败：{err}"))?;
        engine_api::register(&self.lua, &commands, &view, self_id)?;
        input_api::register(&self.lua, &view)?;
        physics_api::register(&self.lua, &commands, &view, self_id)?;
        save_api::register(&self.lua, &view)?;
        self.state = Some(state_api::register(&self.lua).map_err(|err| err.to_string())?);
        self.commands = Some(commands);
        self.self_id = self_id;
        Ok(())
    }

    fn register_commands(
        &self,
        commands: &Rc<RefCell<Vec<Command>>>,
        view: Option<Rc<RefCell<ScriptView>>>,
    ) -> Result<(), String> {
        sandbox::bind_legacy_messages(&self.lua)
            .map_err(|err| format!("注册旧端日志函数失败：{err}"))?;
        let api = self
            .lua
            .create_table()
            .map_err(|err| format!("创建 xgc 表失败：{err}"))?;
        let set_commands = Rc::clone(commands);
        let set_field = self
            .lua
            .create_function(
                move |_, (id, component, field, value): (u64, String, String, mlua::Value)| {
                    let component = component_id(&component)?;
                    let value = lua_to_value(&value)?;
                    if let Some(view) = &view {
                        view.borrow_mut().stage_field(id, component, &field, &value);
                    }
                    set_commands.borrow_mut().push(Command::SetField {
                        entity: EntityId::from_raw(id),
                        component,
                        field,
                        value,
                    });
                    Ok(())
                },
            )
            .map_err(|err| format!("创建 set 失败：{err}"))?;
        api.set("set", set_field)
            .map_err(|err| format!("注册 set 失败：{err}"))?;
        let add_commands = Rc::clone(commands);
        let add = self
            .lua
            .create_function(move |_, (id, component): (u64, String)| {
                add_commands.borrow_mut().push(Command::AddComponent {
                    entity: EntityId::from_raw(id),
                    component: crate::component_data::default_component(&component)?,
                });
                Ok(())
            })
            .map_err(|err| format!("创建 add 失败：{err}"))?;
        api.set("add", add)
            .map_err(|err| format!("注册 add 失败：{err}"))?;
        let remove_commands = Rc::clone(commands);
        let remove = self
            .lua
            .create_function(move |_, (id, component): (u64, String)| {
                remove_commands.borrow_mut().push(Command::RemoveComponent {
                    entity: EntityId::from_raw(id),
                    component: component_id(&component)?,
                });
                Ok(())
            })
            .map_err(|err| format!("创建 remove 失败：{err}"))?;
        api.set("remove", remove)
            .map_err(|err| format!("注册 remove 失败：{err}"))?;
        let log = self
            .lua
            .create_function(sandbox::log)
            .map_err(|err| format!("创建 log 失败：{err}"))?;
        api.set("log", log)
            .map_err(|err| format!("注册 log 失败：{err}"))?;
        self.lua
            .globals()
            .set("xgc", api)
            .map_err(|err| format!("注册 xgc 表失败：{err}"))
    }

    pub fn take_commands(&self) -> Vec<Command> {
        self.commands
            .as_ref()
            .map(|commands| std::mem::take(&mut *commands.borrow_mut()))
            .unwrap_or_default()
    }

    /// 内存上限（字节）；返回旧上限。超限后 Lua 分配失败，不拖垮宿主。
    pub fn set_memory_limit(&self, bytes: usize) -> Result<usize, String> {
        let previous = self
            .lua
            .set_memory_limit(bytes)
            .map_err(|err| format!("设置 Lua 内存上限失败：{err}"))?;
        self.memory_limit.set(bytes);
        Ok(previous)
    }

    pub fn with_world(world: Rc<RefCell<World>>) -> Result<Self, String> {
        let mut host = Self::new()?;
        host.register_world(&world)?;
        host.world = Some(world);
        Ok(host)
    }

    /// 指令预算在每次调用开始时重置，钩子按块计数以减少正常帧的回调开销。
    pub fn set_instruction_limit(&mut self, limit: usize) {
        self.instruction_limit = limit;
    }

    fn with_budget<T>(
        &self,
        context: impl FnOnce() -> String,
        run: impl FnOnce() -> mlua::Result<T>,
    ) -> Result<T, String> {
        let budget = budget::BudgetScope::enter(self.instruction_limit);
        let result = run();
        if budget.exhausted() {
            return Err(format!("{}：Lua 指令预算超限，已中断本次调用", context()));
        }
        result.map_err(|err| format!("{}：{}", context(), self.describe_error(&err)))
    }

    fn describe_error(&self, error: &mlua::Error) -> String {
        let mut cause = error;
        loop {
            match cause {
                mlua::Error::MemoryError(_) => {
                    const KIB: usize = 1024;
                    const MIB: usize = KIB * KIB;
                    let limit = self.memory_limit.get();
                    return match limit {
                        0 => "Lua 内存分配失败，已中断本次调用".into(),
                        n if n % MIB == 0 => {
                            format!("脚本内存超限（上限 {} MiB），已中断本次调用", n / MIB)
                        }
                        n if n % KIB == 0 => {
                            format!("脚本内存超限（上限 {} KiB），已中断本次调用", n / KIB)
                        }
                        n => format!("脚本内存超限（上限 {n} 字节），已中断本次调用"),
                    };
                }
                mlua::Error::CallbackError { cause: next, .. }
                | mlua::Error::BadArgument { cause: next, .. }
                | mlua::Error::WithContext { cause: next, .. } => cause = next,
                _ => return error.to_string(),
            }
        }
    }

    /// 调用生命周期钩子；脚本没有该函数时返回 false。
    pub fn call_hook(&self, name: &str, dt: f32) -> Result<bool, String> {
        self.with_budget(
            || format!("Lua 钩子 {name} 失败"),
            || {
                let LuaValue::Function(function) = self.environment().get::<LuaValue>(name)? else {
                    return Ok(false);
                };
                if name == "on_update" {
                    function.call::<()>(dt)?;
                } else {
                    function.call::<()>(())?;
                }
                Ok(true)
            },
        )
    }

    /// 首次调用触发 `on_start`；重复调用返回 false。
    pub fn start(&self) -> Result<bool, String> {
        if self.started.replace(true) {
            return Ok(false);
        }
        self.call_hook("on_start", 0.0)
    }

    pub fn update(&self, dt: f32) -> Result<bool, String> {
        self.call_hook("on_update", dt)
    }

    fn register_world(&self, world: &Rc<RefCell<World>>) -> Result<(), String> {
        let api = self
            .lua
            .create_table()
            .map_err(|err| format!("创建 xgc 表失败：{err}"))?;
        let count_world = Rc::clone(world);
        let count = self
            .lua
            .create_function(move |_, ()| Ok(count_world.borrow().len() as i64))
            .map_err(|err| format!("创建 entity_count 失败：{err}"))?;
        api.set("entity_count", count)
            .map_err(|err| format!("注册 entity_count 失败：{err}"))?;

        let get_world = Rc::clone(world);
        let get_position = self
            .lua
            .create_function(move |lua, id: u64| {
                let world = get_world.borrow();
                let entity = EntityId::from_raw(id);
                let key = world
                    .key(entity)
                    .ok_or_else(|| mlua::Error::RuntimeError(format!("实体 {id} 不存在")))?;
                let transform = world.get::<Transform>(key).ok_or_else(|| {
                    mlua::Error::RuntimeError(format!("实体 {id} 没有 Transform"))
                })?;
                let table = lua.create_table()?;
                table.set("x", transform.position[0])?;
                table.set("y", transform.position[1])?;
                table.set("z", transform.position[2])?;
                Ok(table)
            })
            .map_err(|err| format!("创建 get_position 失败：{err}"))?;
        api.set("get_position", get_position)
            .map_err(|err| format!("注册 get_position 失败：{err}"))?;

        let set_world = Rc::clone(world);
        let set_position = self
            .lua
            .create_function(move |_, (id, x, y, z): (u64, f32, f32, f32)| {
                let mut world = set_world.borrow_mut();
                let entity = EntityId::from_raw(id);
                let key = world
                    .key(entity)
                    .ok_or_else(|| mlua::Error::RuntimeError(format!("实体 {id} 不存在")))?;
                let transform = world.get_mut::<Transform>(key).ok_or_else(|| {
                    mlua::Error::RuntimeError(format!("实体 {id} 没有 Transform"))
                })?;
                transform.position = [x, y, z];
                Ok(())
            })
            .map_err(|err| format!("创建 set_position 失败：{err}"))?;
        api.set("set_position", set_position)
            .map_err(|err| format!("注册 set_position 失败：{err}"))?;

        let log = self
            .lua
            .create_function(sandbox::log)
            .map_err(|err| format!("创建 log 失败：{err}"))?;
        api.set("log", log)
            .map_err(|err| format!("注册 log 失败：{err}"))?;

        let get_world = Rc::clone(world);
        let get_field = self
            .lua
            .create_function(move |lua, (id, component, field): (u64, String, String)| {
                let component = component_id(&component)?;
                let world = get_world.borrow();
                let value = world
                    .get_field(EntityId::from_raw(id), component, &field)
                    .ok_or_else(|| {
                        mlua::Error::RuntimeError(format!(
                            "实体 {id} 没有字段 {}.{field}",
                            component.0
                        ))
                    })?;
                value_to_lua(lua, &value)
            })
            .map_err(|err| format!("创建 get_field 失败：{err}"))?;
        api.set("get", get_field)
            .map_err(|err| format!("注册 get 失败：{err}"))?;

        let set_world = Rc::clone(world);
        let set_field = self
            .lua
            .create_function(
                move |_, (id, component, field, value): (u64, String, String, mlua::Value)| {
                    let component = component_id(&component)?;
                    let value = lua_to_value(&value)?;
                    let mut world = set_world.borrow_mut();
                    world
                        .set_field(EntityId::from_raw(id), component, &field, &value)
                        .map_err(mlua::Error::RuntimeError)
                },
            )
            .map_err(|err| format!("创建 set_field 失败：{err}"))?;
        api.set("set", set_field)
            .map_err(|err| format!("注册 set 失败：{err}"))?;

        let spawn_world = Rc::clone(world);
        let spawn = self
            .lua
            .create_function(move |_, ()| {
                let mut world = spawn_world.borrow_mut();
                world
                    .next_entity_id()
                    .validate()
                    .map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
                let key = world.spawn((Transform::default(),));
                world
                    .entity(key)
                    .map(|id| id.raw())
                    .ok_or_else(|| mlua::Error::RuntimeError("spawn 失败".to_string()))
            })
            .map_err(|err| format!("创建 spawn 失败：{err}"))?;
        api.set("spawn", spawn)
            .map_err(|err| format!("注册 spawn 失败：{err}"))?;

        let despawn_world = Rc::clone(world);
        let despawn = self
            .lua
            .create_function(move |_, id: u64| {
                let mut world = despawn_world.borrow_mut();
                let key = world
                    .key(EntityId::from_raw(id))
                    .ok_or_else(|| mlua::Error::RuntimeError(format!("实体 {id} 不存在")))?;
                if world.despawn(key) {
                    Ok(true)
                } else {
                    Err(mlua::Error::RuntimeError(format!("实体 {id} 删除失败")))
                }
            })
            .map_err(|err| format!("创建 despawn 失败：{err}"))?;
        api.set("despawn", despawn)
            .map_err(|err| format!("注册 despawn 失败：{err}"))?;

        let add_world = Rc::clone(world);
        let add = self
            .lua
            .create_function(move |_, (id, component): (u64, String)| {
                let component = crate::component_data::default_component(&component)?;
                let mut world = add_world.borrow_mut();
                let plan = world.plan(vec![Command::AddComponent {
                    entity: EntityId::from_raw(id),
                    component,
                }]);
                if !plan.is_valid() {
                    return Err(mlua::Error::RuntimeError(format!(
                        "add 计划无效：{:?}",
                        plan.diagnostics
                    )));
                }
                let _ = world
                    .apply(&plan)
                    .map_err(|diagnostics| mlua::Error::RuntimeError(format!("{diagnostics:?}")))?;
                Ok(())
            })
            .map_err(|err| format!("创建 add 失败：{err}"))?;
        api.set("add", add)
            .map_err(|err| format!("注册 add 失败：{err}"))?;

        let remove_world = Rc::clone(world);
        let remove = self
            .lua
            .create_function(move |_, (id, component): (u64, String)| {
                let component = component_id(&component)?;
                let mut world = remove_world.borrow_mut();
                let plan = world.plan(vec![Command::RemoveComponent {
                    entity: EntityId::from_raw(id),
                    component,
                }]);
                if !plan.is_valid() {
                    return Err(mlua::Error::RuntimeError(format!(
                        "remove 计划无效：{:?}",
                        plan.diagnostics
                    )));
                }
                let _ = world
                    .apply(&plan)
                    .map_err(|diagnostics| mlua::Error::RuntimeError(format!("{diagnostics:?}")))?;
                Ok(())
            })
            .map_err(|err| format!("创建 remove 失败：{err}"))?;
        api.set("remove", remove)
            .map_err(|err| format!("注册 remove 失败：{err}"))?;

        self.lua
            .globals()
            .set("xgc", api)
            .map_err(|err| format!("注册 xgc 表失败：{err}"))
    }

    pub fn world(&self) -> Option<&Rc<RefCell<World>>> {
        self.world.as_ref()
    }

    pub fn run(&self, name: &str, source: &str) -> Result<(), String> {
        self.with_budget(
            || format!("脚本 {name} 执行失败"),
            || {
                compile::compile_text(&self.lua, name, source, Some(self.environment()))?
                    .call::<()>(())
            },
        )
    }

    pub fn eval<T: FromLuaMulti>(&self, source: &str) -> Result<T, String> {
        self.with_budget(
            || "Lua 求值失败".into(),
            || {
                self.lua
                    .load(source)
                    .set_mode(ChunkMode::Text)
                    .set_environment(self.environment())
                    .eval()
            },
        )
    }

    pub fn call<T: FromLua>(&self, name: &str, args: impl IntoLuaMulti) -> Result<T, String> {
        self.call_multi(name, args)
    }

    pub fn call_multi<T: FromLuaMulti>(
        &self,
        name: &str,
        args: impl IntoLuaMulti,
    ) -> Result<T, String> {
        self.with_budget(
            || format!("Lua 函数 {name} 调用失败"),
            || self.environment().get::<Function>(name)?.call(args),
        )
    }

    pub fn set_global(&self, name: &str, value: impl IntoLua) -> Result<(), String> {
        self.with_budget(
            || format!("写入 Lua 全局 {name} 失败"),
            || self.environment().set(name, value),
        )
    }

    pub fn global_is_nil(&self, name: &str) -> Result<bool, String> {
        self.with_budget(
            || format!("读取 Lua 全局 {name} 失败"),
            || {
                Ok(matches!(
                    self.environment().get::<LuaValue>(name)?,
                    LuaValue::Nil
                ))
            },
        )
    }

    /// 供宿主注册 Rust 绑定。运行用户脚本使用 `run` / `eval` / `call`，由它们设置调用预算。
    pub fn lua(&self) -> &Lua {
        &self.lua
    }
}

fn component_id(name: &str) -> mlua::Result<xgc_world::ComponentId> {
    builtin_registry()
        .by_name(name)
        .map(|schema| xgc_world::ComponentId(schema.id))
        .ok_or_else(|| mlua::Error::RuntimeError(format!("未知组件：{name}")))
}
