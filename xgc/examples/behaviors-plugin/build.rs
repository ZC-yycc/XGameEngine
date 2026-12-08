mod metadata;
mod sha256;

use metadata::{Component, Plugin};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::{env, fs, path::PathBuf};
use xgc_base::plugin_abi::{MAX_FIELDS, MAX_STATE_BYTES};

fn identifier(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn emit_component(out: &mut String, component: &Component) {
    let module = component
        .name
        .strip_prefix("behaviors.")
        .expect("BehaviorsDemo 组件名必须使用 behaviors. 前缀");
    assert!(identifier(module), "组件名无法生成 Rust 模块：{module}");
    assert!(!component.summary.trim().is_empty());
    assert!(component.fields.len() <= MAX_FIELDS);
    assert!(component.behavior.state_len as usize <= MAX_STATE_BYTES);
    assert!(!component.behavior.hooks.is_empty());

    writeln!(out, "mod {module} {{").unwrap();
    let mut names = BTreeSet::new();
    for (index, field) in component.fields.iter().enumerate() {
        assert!(identifier(&field.name) && names.insert(&field.name));
        let [min, max] = field.range;
        assert!(min.is_finite() && max.is_finite() && min <= field.default && field.default <= max);
        assert!(field.step.is_finite() && field.step > 0.0);
        assert!(!field.unit.trim().is_empty() && !field.doc.trim().is_empty());
        writeln!(
            out,
            "pub const FIELD_{}: usize = {index};",
            field.name.to_ascii_uppercase()
        )
        .unwrap();
    }
    let hooks: Vec<_> = component
        .behavior
        .hooks
        .iter()
        .map(|(hook, access)| {
            let (reads, writes) = access.masks();
            (hook.number(), reads, writes)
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

fn main() {
    for source in ["plugin.json", "metadata.rs", "sha256.rs"] {
        println!("cargo:rerun-if-changed={source}");
    }
    let bytes = fs::read("plugin.json").expect("读不了 plugin.json");
    assert!(bytes.len() <= 64 * 1024, "描述文件超出 64 KiB");
    let plugin: Plugin = serde_json::from_slice(&bytes).expect("plugin.json 不是示例描述 V1");
    assert_eq!(plugin.format_version, 1);
    assert!(!plugin.plugin_id.trim().is_empty());
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut callbacks = BTreeSet::new();
    let digest = sha256::digest(&bytes);
    let mut code = format!("const METADATA_SHA256: [u8; 32] = {digest:?};\n");
    for component in &plugin.components {
        assert!(component.id != 0 && ids.insert(component.id));
        assert!(names.insert(&component.name));
        let callback = component.behavior.callback_id;
        assert!(callback != 0 && callbacks.insert(callback));
        emit_component(&mut code, component);
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("缺 OUT_DIR"));
    fs::write(output.join("behavior_specs.rs"), code).expect("写不了生成的行为常量");
}
