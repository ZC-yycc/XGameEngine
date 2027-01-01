//! XGC 开发门禁。
//!
//! M0 只做三件事：文件行数预算、crate 依赖方向、schema 确定性。它们都是
//! **可以在本地一条命令跑完**的硬判据；后续的分配 / 确定性 / 基准门禁继续加在这里。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const SOFT_FILE_LINES: usize = 600;
const HARD_FILE_LINES: usize = 1000;

fn main() -> ExitCode {
    let root = workspace_root();
    let mut args = std::env::args().skip(1);
    let command = args.next();

    let result = match command.as_deref() {
        Some("check") => check(&root),
        Some("size") => size(&root),
        Some("deps") => deps(&root),
        Some("schema") => schema_check(),
        Some(other) => {
            eprintln!("未知命令：{other}");
            eprintln!("用法：xtask <check|size|deps|schema>");
            return ExitCode::from(2);
        }
        None => {
            eprintln!("用法：xtask <check|size|deps|schema>");
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(()) => {
            println!("xtask {}: OK", command.as_deref().unwrap_or("check"));
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!(
                "xtask {}: FAILED: {err}",
                command.as_deref().unwrap_or("check")
            );
            ExitCode::from(1)
        }
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace 根目录不可解析")
}

fn check(root: &Path) -> Result<(), String> {
    size(root)?;
    deps(root)?;
    schema_check()?;
    Ok(())
}

fn size(root: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    collect_rust_files(&root.join("crates"), &mut files)?;
    let mut rows: Vec<(usize, PathBuf)> = files
        .into_iter()
        .map(|path| {
            let lines = fs::read_to_string(&path)
                .map(|text| text.lines().count())
                .map_err(|err| format!("读不了 {}: {err}", path.display()))?;
            let relative = path
                .strip_prefix(root)
                .map(Path::to_path_buf)
                .unwrap_or(path.clone());
            Ok((lines, relative))
        })
        .collect::<Result<_, String>>()?;
    rows.sort_by_key(|(lines, _)| std::cmp::Reverse(*lines));

    let mut hard = 0usize;
    for (lines, path) in &rows {
        if *lines > HARD_FILE_LINES {
            hard += 1;
            println!("HARD  {lines:5}  {}", path.display());
        } else if *lines > SOFT_FILE_LINES {
            println!("WARN  {lines:5}  {}", path.display());
        }
    }

    let max = rows.first().map(|(lines, _)| *lines).unwrap_or(0);
    println!(
        "size: {} 个 Rust 文件，最大 {max} 行（软 {SOFT_FILE_LINES} / 硬 {HARD_FILE_LINES}）",
        rows.len()
    );

    if hard > 0 {
        Err(format!("{hard} 个文件超过硬阈值 {HARD_FILE_LINES} 行"))
    } else {
        Ok(())
    }
}

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|err| format!("读不了 {}: {err}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("读不了目录项 {}: {err}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name == "target" || name == ".git" {
                continue;
            }
            collect_rust_files(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn deps(root: &Path) -> Result<(), String> {
    let allowed: &[(&str, &[&str])] = &[
        ("xgc-base", &[]),
        ("xgc-reflect", &["xgc-base", "xgc-reflect-derive"]),
        ("xgc-reflect-derive", &[]),
        ("xgc-world", &["xgc-base", "xgc-reflect"]),
        ("xgc-store", &["xgc-base", "xgc-world"]),
        ("xgc-sim", &["xgc-base", "xgc-world"]),
        (
            "xgc-agent",
            &[
                "xgc-base",
                "xgc-host",
                "xgc-reflect",
                "xgc-render",
                "xgc-script",
                "xgc-sim",
                "xgc-world",
                "xgc-store",
            ],
        ),
        ("xgc-script", &["xgc-asset", "xgc-base", "xgc-world"]),
        ("xgc-ui", &["xgc-reflect"]),
        (
            "xgc-editor",
            &[
                "xgc-ui",
                "xgc-base",
                "xgc-reflect",
                "xgc-sim",
                "xgc-store",
                "xgc-world",
                "xgc-render",
                "xgc-host",
                "xgc-asset",
            ],
        ),
        (
            "xgc-host",
            &[
                "xgc-asset",
                "xgc-audio",
                "xgc-base",
                "xgc-reflect",
                "xgc-render",
                "xgc-script",
                "xgc-sim",
                "xgc-store",
                "xgc-world",
            ],
        ),
        ("xgc-render", &["xgc-asset", "xgc-base", "xgc-world"]),
        ("xgc-asset", &["xgc-base"]),
        ("xgc-audio", &["xgc-sim"]),
        (
            "xgc-player",
            &[
                "xgc-asset",
                "xgc-render",
                "xgc-host",
                "xgc-sim",
                "xgc-store",
                "xgc-world",
            ],
        ),
        (
            "xgc-cli",
            &[
                "xgc-base",
                "xgc-reflect",
                "xgc-world",
                "xgc-store",
                "xgc-sim",
                "xgc-agent",
                "xgc-asset",
                "xgc-render",
                "xgc-host",
                "xgc-script",
                "xgc-audio",
            ],
        ),
        ("xgc-xtask", &["xgc-base", "xgc-reflect", "xgc-world"]),
    ];

    check_manifests(root, allowed)?;
    player_deps(root)?;
    println!("deps: {} 个 crate 的依赖方向正确", allowed.len());
    Ok(())
}

fn check_manifests(root: &Path, allowed: &[(&str, &[&str])]) -> Result<(), String> {
    // Cargo 返回原始包名以及所有平台和可选依赖。别名、表式声明不能绕过依赖边界。
    let output =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(root)
            .args([
                "metadata",
                "--offline",
                "--locked",
                "--no-deps",
                "--format-version",
                "1",
            ])
            .output()
            .map_err(|e| format!("无法读取工作区清单：{e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("无法解析工作区清单：{e}"))?;
    let packages = metadata["packages"].as_array().ok_or("缺少工作区包")?;
    let mut remaining: std::collections::BTreeSet<_> =
        allowed.iter().map(|(name, _)| *name).collect();
    for package in packages {
        let name = package["name"].as_str().ok_or("工作区包缺少名称")?;
        let (_, allowed_deps) = allowed
            .iter()
            .find(|(n, _)| *n == name)
            .ok_or_else(|| format!("未登记 {name} 的依赖边界"))?;
        if !remaining.remove(name) {
            return Err(format!("重复的工作区包 {name}"));
        }
        let deps = package["dependencies"].as_array().ok_or("缺少包依赖")?;
        check_edges(name, allowed_deps, deps)?;
    }
    if !remaining.is_empty() {
        return Err(format!("缺少工作区包 {remaining:?}"));
    }
    Ok(())
}

fn check_edges(name: &str, allowed: &[&str], deps: &[serde_json::Value]) -> Result<(), String> {
    for dep in deps {
        let package = dep["name"].as_str().ok_or("依赖缺少包名")?;
        if package.starts_with("xgame-") {
            return Err(format!("{name} 不能依赖已移除的工作区包 {package}"));
        }
        // 真实入口对照只允许编辑器测试调用 MCP。
        let mcp_test = name == "xgc-editor" && package == "xgc-agent" && dep["kind"] == "dev";
        if package.starts_with("xgc-") && !mcp_test && !allowed.contains(&package) {
            return Err(format!("{name} 依赖 {package}，超出允许集合 {allowed:?}"));
        }
    }
    let required = match name {
        "xgc-editor" => "xgc-ui",
        "xgc-ui" => "xgc-reflect",
        _ => return Ok(()),
    };
    if !deps.iter().any(|d| {
        d["name"] == required
            && d["kind"].is_null()
            && d["target"].is_null()
            && d["optional"] == false
    }) {
        return Err(format!("{name} 必须直接依赖 {required}"));
    }
    Ok(())
}

// 检查实际解析出的传递依赖。编辑器单独使用的特性和测试依赖不能算进正式播放器。
fn player_deps(root: &Path) -> Result<(), String> {
    let tree =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(root)
            .args([
                "tree",
                "--locked",
                "--prefix",
                "none",
                "-e",
                "normal",
                "-p",
                "xgc-player",
            ])
            .output()
            .map_err(|e| format!("无法检查播放器依赖：{e}"))?;
    if !tree.status.success() {
        return Err(String::from_utf8_lossy(&tree.stderr).into_owned());
    }
    let text = String::from_utf8_lossy(&tree.stdout);
    let names: std::collections::BTreeSet<_> = text
        .lines()
        .filter_map(|row| row.split_whitespace().next())
        .collect();
    for name in [
        "eframe",
        "egui",
        "egui-wgpu",
        "egui-winit",
        "xgc-editor",
        "xgc-ui",
    ] {
        if names.contains(name) {
            return Err(format!(
                "正式播放器引入了 {name}，请用 cargo tree -p xgc-player -e normal 查找来源"
            ));
        }
    }
    Ok(())
}

fn schema_check() -> Result<(), String> {
    let registry = xgc_world::builtin_registry();

    let first = serde_json::to_string_pretty(&registry.schema())
        .map_err(|err| format!("schema 序列化失败：{err}"))?;
    let second = serde_json::to_string_pretty(&registry.schema())
        .map_err(|err| format!("schema 序列化失败：{err}"))?;
    if first != second {
        return Err("schema 两次导出不一致".to_string());
    }
    let diagnostics = registry.validate();
    if !diagnostics.is_empty() {
        return Err(format!("schema 语义问题：{} 条", diagnostics.len()));
    }

    println!(
        "schema: {} 个类型，{} 字节，两次导出逐字节相同",
        registry.len(),
        first.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check_edges;
    use serde_json::json;

    #[test]
    fn platform_alias_cannot_hide_a_ui_dependency() {
        // 使用 Cargo 解析真实的平台表和别名，避免测试直接提供已经解析好的包名。
        let temp = std::env::temp_dir().join(format!("xgc-deps-{}", std::process::id()));
        std::fs::create_dir(&temp).unwrap();
        let ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../xgc-ui");
        let manifest = format!(
            r#"[workspace]
[package]
name = "xgc-host"
version = "0.1.0"
edition = "2021"
[lib]
path = "lib.rs"
[target.'cfg(windows)'.dependencies]
widgets = {{ package = "xgc-ui", path = {} }}
"#,
            serde_json::to_string(&ui).unwrap()
        );
        std::fs::write(temp.join("Cargo.toml"), manifest).unwrap();
        std::fs::write(temp.join("lib.rs"), "").unwrap();
        let result = super::check_manifests(&temp, &[("xgc-host", &["xgc-reflect"])]);
        std::fs::remove_dir_all(&temp).unwrap();
        let error = result.unwrap_err();
        assert!(error.contains("xgc-host 依赖 xgc-ui"), "{error}");
    }

    #[test]
    fn ui_requires_normal_reflection_and_cannot_import_the_world() {
        let reflect = json!({"name":"xgc-reflect", "kind":null, "target":null, "optional":false});
        let check = |deps: &[_]| check_edges("xgc-ui", &["xgc-reflect"], deps);
        check(std::slice::from_ref(&reflect)).unwrap();
        for kind in ["dev", "build"] {
            let mut test = reflect.clone();
            test["kind"] = kind.into();
            assert!(check(&[test]).is_err());
        }
        let world = json!({"name":"xgc-world", "kind":"dev", "rename":"entities"});
        assert!(check(&[reflect, world]).is_err());
        assert!(check_edges("xgc-editor", &["xgc-ui"], &[]).is_err());
    }
}
