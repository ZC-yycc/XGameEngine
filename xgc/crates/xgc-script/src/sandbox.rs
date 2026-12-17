//! 标准库的动态加载仍使用同一 VM 的内存和指令上限。

use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

use mlua::{Function, Lua, String as LuaString, Table, Value};

fn emit(message: fmt::Arguments<'_>) {
    eprintln!("[lua] {message}");
}

pub(super) fn log(_: &Lua, message: LuaString) -> mlua::Result<()> {
    emit(format_args!("{}", message.to_string_lossy()));
    Ok(())
}

/// 旧端 `warn(ctx, msg)` / `error(ctx, msg)` 是写 Console 的非抛出日志。
///
/// `ctx` 在旧脚本里是表（本仓库还有少量测试把 `ctx` 当 userdata 透传），而标准库的
/// `error('msg')` 与 `warn('@on')` / `warn('msg')` 首参是字符串或数字。这里按首参是否为
/// 表 / userdata 分派：旧签名只写 stderr（`warning:` / `error:`），其余参数原样交回标准
/// 函数，保住 XGC 现有测试对标准 `error` 抛错与 `warn` 开关的依赖。
pub(super) fn bind_legacy_messages(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    let standard_warn: Function = globals.get("warn")?;
    let standard_error: Function = globals.get("error")?;
    let warn = lua.create_function(move |_, args: mlua::Variadic<Value>| {
        if matches!(args.first(), Some(Value::Table(_) | Value::UserData(_))) {
            emit(format_args!("warning: {}", text_of(args.get(1))));
            Ok(())
        } else {
            standard_warn.call::<()>(args)
        }
    })?;
    let error = lua.create_function(move |_, args: mlua::Variadic<Value>| {
        if matches!(args.first(), Some(Value::Table(_) | Value::UserData(_))) {
            emit(format_args!("error: {}", text_of(args.get(1))));
            Ok(())
        } else {
            standard_error.call::<()>(args)
        }
    })?;
    globals.set("warn", warn)?;
    globals.set("error", error)?;
    Ok(())
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Nil) => String::new(),
        Some(Value::String(text)) => text.to_string_lossy().to_string(),
        Some(Value::Integer(number)) => number.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Boolean(flag)) => flag.to_string(),
        Some(other) => format!("{other:?}"),
    }
}

pub(super) fn configure(lua: &Lua) -> mlua::Result<Function> {
    let warning = RefCell::new((false, false, String::new()));
    lua.set_warning_function(move |_, text, continues| {
        let (enabled, continuing, message) = &mut *warning.borrow_mut();
        if !*continuing && !continues && text.starts_with('@') {
            match text {
                "@on" => *enabled = true,
                "@off" => *enabled = false,
                _ => {}
            }
        } else if *enabled {
            message.push_str(text);
            if !continues {
                emit(format_args!("warning: {message}"));
                message.clear();
            }
        }
        *continuing = continues;
        Ok(())
    });
    let globals = lua.globals();
    // Lua 默认装载的 base 库也有文件入口，与 io / os 的开关无关。
    globals.raw_set("dofile", Value::Nil)?;
    globals.raw_set("loadfile", Value::Nil)?;
    // 垃圾回收由宿主管理，模块初始化不能在活动 VM 中主动触发终结器。
    globals.raw_set("collectgarbage", Value::Nil)?;
    // stdout 由帧轨迹和 stdio 协议使用；脚本诊断统一写到 stderr。
    let emit = lua.create_function(log)?;
    // 保留字符串、读取器和可选环境。只允许文本，避免绕过宿主的文本编译边界。
    lua.load(
        r#"
        local emit, to_text, join = ..., tostring, table.concat
        local native_load, select_arg = load, select
        -- 字符串的方法表属于整个 VM，候选模块不能借它改写活动模块的标准库。
        getmetatable('').__metatable = false
        function print(...)
            local fields = {}
            for i = 1, select_arg('#', ...) do
                fields[i] = to_text((select_arg(i, ...)))
            end
            emit(join(fields, '\t'))
        end
        local function make_load(environment)
            return function(chunk, name, mode, ...)
                if mode == 'b' then return nil, 'Lua only accepts text chunks' end
                if select_arg('#', ...) == 0 then
                    return native_load(chunk, name, 't', environment)
                end
                return native_load(chunk, name, 't', ...)
            end
        end
        load = make_load(_G)
        return make_load
        "#,
    )
    .set_name("=xgc-sandbox")
    .call(emit)
}

pub(super) fn module_environment(lua: &Lua, load_factory: &Function) -> mlua::Result<Table> {
    let fallback = copy_globals(lua, lua.globals())?;
    let (environment, _) = environment(lua, load_factory, fallback)?;
    Ok(environment)
}

/// 挂载初始化只执行一次。先记录是否取用了实体绑定，返回批回调时再封住这些入口。
pub(super) struct MountEnvironment {
    environment: Table,
    metatable: Table,
    mounted: Table,
    standard: Table,
    used_mount_binding: Rc<Cell<bool>>,
}

impl MountEnvironment {
    pub(super) fn new(lua: &Lua, load_factory: &Function, base: &Table) -> mlua::Result<Self> {
        let mounted = copy_globals(lua, lua.globals())?;
        let standard = lua.create_table()?;
        let bindings = lua.create_table()?;
        let globals = lua.globals();
        for pair in mounted.pairs::<Value, Value>() {
            let (key, value) = pair?;
            let is_legacy_message = match &key {
                Value::String(name) => match name.to_str() {
                    Ok(name) => {
                        let name: &str = &name;
                        name == "warn" || name == "error"
                    }
                    Err(_) => false,
                },
                _ => false,
            };
            if is_legacy_message {
                // 包装函数要计入挂载视图（旧脚本按 `warn(ctx, msg)` / `error(ctx, msg)`
                // 调用），但批模块只允许标准库：把 `base` 里的原函数放进 `standard`，
                // 且不进 `bindings`（否则批模块用它们就会被判成用了引擎绑定）。
                standard.raw_set(key.clone(), base.raw_get::<Value>(key.clone())?)?;
                continue;
            }
            if globals.raw_get::<Value>(key.clone())? == base.raw_get::<Value>(key.clone())? {
                // 顶层对本模块标准库副本的修改也要随候选环境一起保留。
                standard.raw_set(key, value)?;
            } else {
                bindings.raw_set(key, true)?;
            }
        }
        let used_mount_binding = Rc::new(Cell::new(false));
        let probe = Rc::clone(&used_mount_binding);
        let available = mounted.clone();
        let resolve = lua.create_function(move |_, (_env, name): (Table, Value)| {
            if bindings
                .raw_get::<Option<bool>>(name.clone())?
                .unwrap_or(false)
            {
                probe.set(true);
            }
            available.raw_get::<Value>(name)
        })?;
        let (environment, metatable) = environment(lua, load_factory, resolve)?;
        Ok(Self {
            environment,
            metatable,
            mounted,
            standard,
            used_mount_binding,
        })
    }

    pub(super) fn table(&self) -> Table {
        self.environment.clone()
    }

    pub(super) fn finish(self, batch: bool) -> mlua::Result<Table> {
        if batch && self.used_mount_binding.get() {
            return Err(mlua::Error::RuntimeError(
                "批模块初始化只使用标准库，实体读写请放在 update(batch) 内".into(),
            ));
        }
        let globals = if batch { self.standard } else { self.mounted };
        self.metatable.raw_set("__index", globals)?;
        Ok(self.environment)
    }
}

pub(super) fn globals_before_mount(lua: &Lua) -> mlua::Result<Table> {
    let base = lua.create_table()?;
    for pair in lua.globals().pairs::<Value, Value>() {
        let (key, value) = pair?;
        base.raw_set(key, value)?;
    }
    Ok(base)
}

fn copy_globals(lua: &Lua, globals: Table) -> mlua::Result<Table> {
    let fallback = lua.create_table()?;
    for pair in globals.pairs::<mlua::String, Value>() {
        let (key, value) = pair?;
        if key == "_G" || key == "load" {
            continue;
        }
        // 标准库和绑定表内只有常量与函数。候选脚本改表时只会改到自己的副本。
        let value = if let Value::Table(source) = value {
            let table = lua.create_table()?;
            for entry in source.pairs::<Value, Value>() {
                let (key, value) = entry?;
                table.raw_set(key, value)?;
            }
            Value::Table(table)
        } else {
            value
        };
        fallback.raw_set(key, value)?;
    }
    Ok(fallback)
}

fn environment(
    lua: &Lua,
    load_factory: &Function,
    fallback: impl mlua::IntoLua,
) -> mlua::Result<(Table, Table)> {
    let environment = lua.create_table()?;
    let metatable = lua.create_table()?;
    metatable.raw_set("__index", fallback)?;
    metatable.raw_set("__metatable", false)?;
    environment.set_metatable(Some(metatable.clone()));
    environment.raw_set("_G", environment.clone())?;
    environment.raw_set("load", load_factory.call::<Function>(environment.clone())?)?;
    Ok((environment, metatable))
}
