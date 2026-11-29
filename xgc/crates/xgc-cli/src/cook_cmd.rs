//! `xgc cook <项目根> <输出目录>`：复制运行时资产并写 cook.json。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use xgc_asset::{
    resolve_read_path, AssetCatalog, CookRuntime, PackTarget, PrefabDependencies, SearchPaths,
};
use xgc_base::path::normalize_project_relative;
use xgc_store::{load_world, load_world_binary, resolve_prefab, save_world, save_world_binary};
use xgc_world::{builtin_registry, World, WorldData};

use crate::runtime_cmd::{load_native_runtime, runner_with_runtime};

fn cook_runtime(root: &Path) -> Result<CookRuntime, String> {
    Ok(load_native_runtime(root)?.unwrap_or_else(|| CookRuntime::standalone(root)))
}

pub fn cook(root: Option<&str>, out: Option<&str>) -> ExitCode {
    let (Some(root), Some(out)) = (root, out) else {
        eprintln!("用法：xgc cook <项目根> <输出目录>");
        return ExitCode::from(2);
    };
    let root = Path::new(root);
    let runtime = match cook_runtime(root) {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    let search = SearchPaths::new(&runtime.search_paths);
    let registry = builtin_registry();
    let mut prefab_bytes = BTreeMap::new();
    match xgc_asset::cook_project_with_prefab_dependencies(
        root,
        Path::new(out),
        runtime,
        |root, catalog, path| {
            read_prefab_dependencies(root, catalog, path, &search, &registry, &mut prefab_bytes)
        },
    ) {
        Ok(manifest) => {
            let bytes: u64 = manifest.files.iter().map(|file| file.size).sum();
            println!(
                "cook: {} 个文件，{} 字节 -> {}",
                manifest.files.len(),
                bytes,
                out
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("烹饪失败：{err}");
            ExitCode::from(1)
        }
    }
}

/// `xgc pack <世界.json> <项目根> <输出目录>`：烹饪资产 + 写 cooked world。
pub fn pack(world_path: Option<&str>, root: Option<&str>, out: Option<&str>) -> ExitCode {
    let (Some(world_path), Some(root), Some(out)) = (world_path, root, out) else {
        eprintln!("用法：xgc pack <世界.json> <项目根> <输出目录>");
        return ExitCode::from(2);
    };
    let root = Path::new(root);
    let world_path = Path::new(world_path);
    // 先执行恢复，读取入参的错误仍保留原来的退出码和优先级。
    let target = PackTarget::prepare(root, world_path, Path::new(out));
    let data = match load_world(world_path) {
        Ok(data) => data,
        Err(err) => {
            eprintln!("读取世界失败：{err}");
            return ExitCode::from(2);
        }
    };
    let runtime = match cook_runtime(root) {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    let target = match target {
        Ok(target) => target,
        Err(err) => {
            eprintln!("烹饪失败：{err}");
            return ExitCode::from(1);
        }
    };
    let search = SearchPaths::new(&runtime.search_paths);
    let registry = builtin_registry();
    let mut prefab_bytes = BTreeMap::new();
    let (manifest, warning) = match xgc_asset::pack_project(
        &target,
        runtime,
        |root, catalog| referenced_paths(root, &data, catalog, &search, &registry),
        |root, catalog, path| {
            read_prefab_dependencies(root, catalog, path, &search, &registry, &mut prefab_bytes)
        },
        |package| write_and_check_worlds(package, &data),
    ) {
        Ok(result) => result,
        Err(err) => {
            eprintln!("烹饪失败：{err}");
            return ExitCode::from(1);
        }
    };
    if let Some(warning) = warning {
        eprintln!("{warning}");
    }
    println!(
        "pack: {} 个文件（含 world.json） -> {}",
        manifest.files.len(),
        out
    );
    ExitCode::SUCCESS
}

fn write_and_check_worlds(package: &Path, data: &WorldData) -> Result<(), String> {
    let json = package.join("world.json");
    let binary = package.join("world.xgcb");
    save_world(&json, data).map_err(|err| format!("写入 cooked world 失败：{err}"))?;
    save_world_binary(&binary, data)
        .map_err(|err| format!("写入二进制 cooked world 失败：{err}"))?;
    let text_copy = load_world(&json).map_err(|err| format!("校验 cooked world 失败：{err}"))?;
    let binary_copy =
        load_world_binary(&binary).map_err(|err| format!("校验二进制 cooked world 失败：{err}"))?;
    if text_copy != binary_copy {
        return Err("cooked JSON 与二进制世界内容不同".into());
    }
    World::new()
        .restore_world_data(&binary_copy)
        .map_err(|err| format!("恢复 cooked world 失败：{err}"))
}

/// `xgc run-cooked <输出目录> [帧]`：从 cooked 目录加载世界并跑脚本。
pub fn run_cooked(dir: Option<&str>, frames: Option<&str>) -> ExitCode {
    let Some(dir) = dir else {
        eprintln!("用法：xgc run-cooked <输出目录> [帧数]");
        return ExitCode::from(2);
    };
    let dir = Path::new(dir);
    let runtime = match xgc_asset::verify_manifest(dir) {
        Ok(manifest) => manifest.map_or_else(CookRuntime::default, |manifest| manifest.runtime),
        Err(differences) => {
            for line in &differences {
                eprintln!("{line}");
            }
            return ExitCode::from(1);
        }
    };
    let frames: u64 = match frames.map(str::parse::<u64>).transpose() {
        Ok(frames) => frames.unwrap_or(60),
        Err(_) => {
            eprintln!("帧数不是整数");
            return ExitCode::from(2);
        }
    };
    let data = match if dir.join("world.xgcb").exists() {
        xgc_store::load_world_binary(&dir.join("world.xgcb"))
    } else {
        load_world(&dir.join("world.json"))
    } {
        Ok(data) => data,
        Err(err) => {
            eprintln!("读取 cooked world 失败：{err}");
            return ExitCode::from(2);
        }
    };
    let mut world = World::new();
    if let Err(err) = world.restore_world_data(&data) {
        eprintln!("恢复世界失败：{err}");
        return ExitCode::from(2);
    }
    let mut runner = runner_with_runtime(world, dir, &runtime);
    for _ in 0..frames {
        if let Err(err) = runner.step() {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    }
    let world = runner.world();
    println!(
        "run-cooked: frames={frames} entities={} scripts={} hash={:016x}",
        world.len(),
        runner.script_count(),
        world.state_hash()
    );
    ExitCode::SUCCESS
}

fn read_prefab_dependencies(
    root: &Path,
    catalog: &AssetCatalog,
    path: &Path,
    search: &SearchPaths,
    registry: &xgc_reflect::Registry,
    prefab_bytes: &mut BTreeMap<PathBuf, Vec<u8>>,
) -> Result<PrefabDependencies, String> {
    let prefab = resolve_prefab(
        root,
        path,
        registry,
        |reference| catalog.resolve_unique(reference).map(Path::to_path_buf),
        |path| catalog.unique_reference_for_path(path),
        |path| match prefab_bytes.entry(path.to_path_buf()) {
            std::collections::btree_map::Entry::Occupied(entry) => Ok(entry.get().clone()),
            std::collections::btree_map::Entry::Vacant(entry) => {
                // 基资产可能先被变体读取，随后才被选入包。校验和复制始终使用首次读取的原文。
                Ok(entry.insert(fs::read(path)?).clone())
            }
        },
    )
    .map_err(|err| {
        let relative = path.strip_prefix(root).unwrap_or(path);
        format!("读取预制体 {} 失败：{err}", relative.display())
    })?;
    let mut paths = referenced_paths(root, &prefab.world, catalog, search, registry);
    let mut layers = prefab.layers.into_iter();
    let bytes = layers.next().expect("解析结果包含目标预制体").bytes;
    for layer in layers {
        let relative = project_relative(root, &layer.path)
            .ok_or_else(|| format!("预制体基资产 {} 不是可组包的项目路径", layer.path.display()))?;
        paths.insert(relative);
    }
    Ok(PrefabDependencies { paths, bytes })
}

fn referenced_paths(
    root: &Path,
    data: &WorldData,
    catalog: &AssetCatalog,
    search: &SearchPaths,
    registry: &xgc_reflect::Registry,
) -> BTreeSet<String> {
    let mut keep = BTreeSet::new();
    let direct = SearchPaths::default();
    for component in data.entities.iter().flat_map(|entity| &entity.components) {
        if let Some(schema) = registry.get(component.component) {
            schema.visit_asset_references(&component.fields, |kind, _, reference| {
                let search = if kind.uses_search_paths() {
                    search
                } else {
                    &direct
                };
                let Ok(path) = resolve_read_path(root, reference, search, Some(catalog)) else {
                    return;
                };
                if let Some(relative) = project_relative(root, &path) {
                    keep.insert(relative);
                }
            });
        }
    }
    keep
}

fn project_relative(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?.to_str()?;
    normalize_project_relative(relative).ok()
}
