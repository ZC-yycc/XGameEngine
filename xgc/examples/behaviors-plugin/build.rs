use std::collections::BTreeSet;
use std::fmt::Write;
use std::{env, fs, path::PathBuf};
use xgc_base::plugin_metadata::{parse_plugin_metadata, BehaviorComponent, Hook};

fn identifier(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn emit_component(out: &mut String, component: &BehaviorComponent) {
    let module = component
        .name
        .strip_prefix("behaviors.")
        .expect("XGame 行为插件 组件名必须使用 behaviors. 前缀");
    assert!(identifier(module), "组件名无法生成 Rust 模块：{module}");

    writeln!(out, "mod {module} {{").unwrap();
    let mut names = BTreeSet::new();
    for (index, field) in component.fields.iter().enumerate() {
        // 这里只校验额外的 Rust 代码生成约束，作者声明由共享解析器和目录校验。
        assert!(identifier(&field.name) && names.insert(&field.name));
        writeln!(
            out,
            "pub const FIELD_{}: usize = {index};",
            field.name.to_ascii_uppercase()
        )
        .unwrap();
    }
    for method in &component.methods {
        assert!(identifier(&method.name));
        writeln!(
            out,
            "pub const METHOD_{}: u32 = {};",
            method.name.to_ascii_uppercase(),
            method.callback_id
        )
        .unwrap();
    }
    let hooks: Vec<_> = Hook::ALL
        .into_iter()
        .filter_map(|hook| {
            component
                .behavior
                .hooks
                .get(hook)
                .map(|access| (hook.number(), access.reads, access.writes))
        })
        .collect();
    writeln!(
        out,
        "pub const CALLBACK_ID: u32 = {};",
        component.behavior.callback_id
    )
    .unwrap();
    writeln!(
        out,
        "pub const SPEC: super::BehaviorSpec = super::BehaviorSpec {{"
    )
    .unwrap();
    writeln!(
        out,
        "field_count: {}, state_len: {}, hooks: &{hooks:?}, }};\n}}",
        component.fields.len(),
        component.behavior.state_len
    )
    .unwrap();
}

fn metadata_digest(bytes: &[u8]) -> [u8; 32] {
    #[cfg(windows)]
    {
        xgc_base::sha256(bytes).expect("无法计算插件描述 SHA-256")
    }
    #[cfg(not(windows))]
    {
        let _ = bytes;
        panic!("XGame 行为插件 DLL 示例需在 Windows 上构建和回放");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=plugin.json");
    let bytes = fs::read("plugin.json").expect("读不了 plugin.json");
    let plugin = parse_plugin_metadata(&bytes).expect("plugin.json 不是合法的插件描述");
    let digest = metadata_digest(&bytes);
    let mut code = format!("const METADATA_SHA256: [u8; 32] = {digest:?};\n");
    for component in &plugin.components {
        emit_component(&mut code, component);
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("缺 OUT_DIR"));
    fs::write(output.join("behavior_specs.rs"), code).expect("写不了生成的行为常量");
}
