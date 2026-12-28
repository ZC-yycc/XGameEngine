//! 构建开发工具时从锁定依赖生成玩家许可材料。导出机无需 Cargo 或本机缓存。
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    for path in [
        "../../Cargo.lock",
        "../../Cargo.toml",
        "../xgc-player/Cargo.toml",
        "../xgc-render/fonts/OFL.txt",
        "build.rs",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // 已经进行过 Cargo 依赖解析，仅查看本平台、当前锁文件中的运行依赖。
    let output = Command::new(env::var_os("CARGO").unwrap())
        .args([
            "metadata",
            "--offline",
            "--locked",
            "--format-version",
            "1",
            "--filter-platform",
        ])
        .arg(env::var("TARGET").unwrap())
        .output()
        .expect("读取依赖清单");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let packages = data["packages"].as_array().unwrap();
    let nodes: BTreeMap<_, _> = data["resolve"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n["id"].as_str().unwrap(), &n["deps"]))
        .collect();
    let mut todo: Vec<_> = packages
        .iter()
        .filter(|p| p["name"] == "xgc-player")
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert!(!todo.is_empty());
    let mut runtime = BTreeSet::new();
    while let Some(id) = todo.pop() {
        if !runtime.insert(id) {
            continue;
        }
        for edge in nodes[id].as_array().unwrap() {
            if edge["dep_kinds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k["kind"].is_null())
                || edge["name"] == "lua_src"
            {
                todo.push(edge["pkg"].as_str().unwrap());
            }
        }
    }
    let mut text = String::from("XGame Core (XGC) — MIT OR Apache-2.0\n\n");
    text.push_str(include_str!("../xgc-render/fonts/OFL.txt"));
    text.push('\n');
    let mut bodies = BTreeMap::<String, usize>::new();
    for p in packages {
        if !runtime.contains(p["id"].as_str().unwrap()) {
            continue;
        }
        let name = p["name"].as_str().unwrap();
        let dir = Path::new(p["manifest_path"].as_str().unwrap())
            .parent()
            .unwrap();
        if name.starts_with("xgc-") {
            println!(
                "cargo:rerun-if-changed={}",
                dir.join("Cargo.toml").display()
            );
            continue;
        }
        let mut files = BTreeSet::new();
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            let file = path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_ascii_uppercase();
            if path.is_file()
                && ["LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"]
                    .iter()
                    .any(|s| file.starts_with(s))
            {
                files.insert(path);
            }
        }
        if let Some(file) = p["license_file"].as_str() {
            files.insert(dir.join(file));
        }
        if name == "epaint_default_fonts" {
            for file in [
                "OFL.txt",
                "UFL.txt",
                "Hack-Regular.txt",
                "emoji-icon-font-mit-license.txt",
            ] {
                files.insert(dir.join("fonts").join(file));
            }
        }
        write!(
            text,
            "{} {} | {}",
            name,
            p["version"].as_str().unwrap(),
            p["license"].as_str().unwrap_or("LICENSE")
        )
        .unwrap();
        if let Some(url) = p["repository"]
            .as_str()
            .filter(|s| s.starts_with("https://"))
        {
            write!(text, " | {url}").unwrap();
        }
        for file in files {
            let bytes = fs::read(&file).unwrap_or_else(|e| panic!("{}：{e}", file.display()));
            let body = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
            let next = bodies.len() + 1;
            let id = bodies.entry(body).or_insert(next);
            write!(text, " [{id}]").unwrap();
        }
        text.push('\n');
    }
    let mut sections: Vec<_> = bodies.into_iter().collect();
    sections.sort_by_key(|pair| pair.1);
    for (body, id) in sections {
        writeln!(text, "\n[{id}]\n{body}").unwrap();
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("game-licenses.txt"),
        text,
    )
    .unwrap();
}
