//! 用脚本手册核对实体挂载环境，避免维护第二份函数清单。

use std::collections::BTreeSet;
use std::path::Path;

use mlua::{Function, Table, Value};

use crate::{sandbox, LuaHost};

fn documented_functions(reference: &str) -> BTreeSet<&str> {
    let mut names = BTreeSet::new();
    // 同一行可能列出多组签名。只看首列，跳过说明里的调用示例和 function 开头的钩子。
    for row in reference.lines() {
        let Some((column, _)) = row.strip_prefix('|').and_then(|row| row.split_once('|')) else {
            continue;
        };
        for signature in column.split('`').skip(1).step_by(2) {
            let Some((name, _)) = signature.split_once('(') else {
                continue;
            };
            if !name.starts_with("function ") {
                assert!(names.insert(name), "脚本手册重复声明 {name}");
            }
        }
    }
    names
}

#[test]
fn mounted_globals_match_script_reference() -> Result<(), Box<dyn std::error::Error>> {
    let reference = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../Docs/脚本API.md"),
    )?;
    let expected = documented_functions(&reference);
    assert_eq!(expected.len(), 186, "脚本手册的全局函数数量变化");

    let mut host = LuaHost::new()?;
    let base = sandbox::globals_before_mount(&host.lua)?;
    host.register_mounted(Default::default(), Default::default(), 0)?;
    let module = host.prepare_mount("probe.lua", "function start(ctx) end", Some(&base))?;
    host.commit_module(module);
    let environment = host.environment();
    let mut mounted = BTreeSet::new();
    for pair in host.lua.globals().pairs::<String, Value>() {
        let (name, value) = pair?;
        // 比较同一 VM 内的函数身份，确保 warn 和 error 确实注册了引擎日志入口。
        if !matches!(value, Value::Function(_)) || base.raw_get::<Value>(name.as_str())? == value {
            continue;
        }
        // 模块通过元表读取绑定，直接枚举 _G 无法确认脚本实际可见的函数。
        assert_eq!(
            environment.get::<Value>(name.as_str())?,
            value,
            "实体模块无法访问绑定 {name}"
        );
        mounted.insert(name);
    }
    let actual = mounted.iter().map(String::as_str).collect::<BTreeSet<_>>();
    assert!(
        actual == expected,
        "缺少的绑定 {:?}，手册未列出的绑定 {:?}",
        expected.difference(&actual).collect::<Vec<_>>(),
        actual.difference(&expected).collect::<Vec<_>>()
    );

    let mut commands = environment
        .get::<Table>("xgc")?
        .pairs::<String, Function>()
        .map(|pair| pair.map(|(name, _)| name))
        .collect::<mlua::Result<Vec<_>>>()?;
    commands.sort();
    assert_eq!(
        commands,
        ["add", "invoke", "log", "methods", "remove", "set"]
    );
    Ok(())
}
