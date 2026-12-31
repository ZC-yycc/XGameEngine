//! 资产烹饪、游戏组包及验证后的无头运行。全量和增量采用同一份依赖闭包。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use xgc_asset::{
    cooked_world_path, resolve_read_path, AssetCatalog, CookContent, CookRuntime, PackTarget,
    PrefabDependencies, SearchPaths,
};
use xgc_base::path::normalize_project_relative;
use xgc_base::scene_catalog::SceneCatalog;
use xgc_host::{native::NativePluginTrust, CookedOpenError, CookedSession};
use xgc_reflect::{AssetKind, Registry};
use xgc_store::{
    load_world, load_world_binary, resolve_prefab, save_world_binary, NativePluginDeclaration,
    NativePluginGrant, ProjectSession,
};
use xgc_world::{builtin_registry, ProjectComponents, World, WorldData};

use crate::runtime_cmd::{native_runtime, read_native_manifest};

use self::delivery::Destination;

pub(crate) mod delivery;
pub(crate) mod publisher;

fn cook(root: &Path, out: Destination<'_>) -> CommandResult {
    let project =
        read_native_manifest(&root.join("project.xgc"), "xgc cook").map_err(|err| (2, err))?;
    let runtime = project
        .as_ref()
        .map_or_else(|| CookRuntime::standalone(root), native_runtime);
    let search = SearchPaths::new(&runtime.search_paths);
    let registry = builtin_registry();
    let mut prefabs = PrefabInputs::new(project.as_ref().map(|m| m.next_entity_id));
    let manifest = xgc_asset::cook_project_with_prefab_dependencies(
        root,
        out.path,
        out.base_manifest,
        runtime,
        xgc_render::validate_project_surfaces,
        |root, catalog, path| {
            read_prefab_dependencies(root, catalog, path, &search, &registry, &mut prefabs, false)
        },
    )
    .map_err(|err| (1, format!("烹饪失败：{err}")))?;
    let bytes: u64 = manifest.files.iter().map(|file| file.size).sum();
    out.report(
        "cook",
        format_args!("{} 个文件，{bytes} 字节", manifest.files.len()),
    );
    Ok(())
}

type CommandResult = Result<(), (u8, String)>;

fn command_result(result: CommandResult) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, err)) => {
            eprintln!("{err}");
            ExitCode::from(code)
        }
    }
}

fn pack_native(path: &Path, out: Destination<'_>) -> CommandResult {
    let session = ProjectSession::open(path).map_err(|err| (2, format!("读取项目失败：{err}")))?;
    pack_session(&session, out, None, None)
}

#[cfg(windows)]
pub(crate) fn game_package(
    session: &ProjectSession,
    output: &Path,
    entry: Option<&str>,
    quality: Option<xgc_base::render_settings::QualityPreset>,
) -> Result<(), String> {
    pack_session(
        session,
        Destination {
            path: output,
            base_manifest: None,
        },
        entry,
        quality,
    )
    .map_err(|(_, message)| message)
}

fn pack_session(
    session: &ProjectSession,
    out: Destination<'_>,
    entry: Option<&str>,
    quality: Option<xgc_base::render_settings::QualityPreset>,
) -> CommandResult {
    let manifest = session.manifest();
    let mut catalog = manifest.scene_catalog.clone();
    if let Some(scene) = entry {
        catalog.entry_scene = catalog
            .select(Some(scene))
            .map_err(|e| (2, e))?
            .1
            .to_owned();
    }
    let mut runtime = native_runtime(manifest);
    if quality.is_some() {
        runtime.quality = xgc_base::render_settings::RenderQuality {
            preset: quality,
            ..Default::default()
        };
    }
    let mut paths = catalog
        .files
        .iter()
        .map(|file| session.scene_path(&file.world))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| (2, err.to_string()))?;
    let mut native_plugins = manifest.native_plugins.clone();
    let mut native_files = BTreeMap::new();
    if !native_plugins.is_empty() {
        let files = session
            .native_plugin_files()
            .map_err(|err| (2, err.to_string()))?;
        for (plugin, mut file) in native_plugins.iter_mut().zip(files) {
            // Store 已校验路径。目标保留项目相对路径，复制内容则取自核验句柄。
            for path in [&mut plugin.metadata, &mut plugin.library] {
                *path = normalize_project_relative(path).map_err(|err| (2, err.to_string()))?;
                paths.push(session.root().join(&*path));
            }
            native_files.insert(plugin.metadata.clone(), file.metadata_bytes().to_vec());
            native_files.insert(
                plugin.library.clone(),
                file.read_library()
                    .map_err(|err| (2, format!("读取原生插件 {} 失败：{err}", plugin.library)))?,
            );
        }
    }
    let inputs: Vec<_> = std::iter::once(session.manifest_path())
        .chain(paths.iter().map(PathBuf::as_path))
        .collect();
    let target = out.prepare(session.root(), &inputs);

    let assets = xgc_asset::AssetPaths::new(session.root(), SearchPaths::default(), None);
    let text =
        crate::runtime_cmd::automation_text(&assets, || xgc_host::project_input_map(session))
            .map_err(|err| (2, err))?;
    let mut worlds = BTreeMap::new();
    let mut seen_ids = BTreeMap::new();
    for file in &catalog.files {
        let data = session
            .load_scene(&file.world)
            .map_err(|err| (2, format!("读取世界 {} 失败：{err}", file.world)))?;
        check_project_watermark(&file.world, &data, manifest.next_entity_id)
            .map_err(|err| (2, err))?;
        for entity in &data.entities {
            for raw in entity
                .components
                .iter()
                .filter_map(crate::check_cmd::ui_text)
            {
                text.display(raw)
                    .map_err(|err| (2, format!("{} 实体 {}：{err}", file.world, entity.id)))?;
            }
            if let Some(first) = seen_ids.insert(entity.id, &file.world) {
                return Err((
                    2,
                    format!("{}：实体 ID {} 已出现在 {first}", file.world, entity.id),
                ));
            }
        }
        worlds.insert(file.scene.clone(), data);
    }
    publish_pack(
        target,
        out,
        PackInput {
            runtime,
            catalog,
            project_watermark: Some(manifest.next_entity_id),
            next_entity_id: manifest.next_entity_id,
            worlds,
            require_dependencies: true,
            components: (!native_plugins.is_empty()).then(|| session.project_components()),
            native_plugins,
            native_files,
        },
    )
}

fn pack_world(world_path: &Path, root: &Path, out: Destination<'_>) -> CommandResult {
    // 先恢复上个包，即使本次输入不存在或无法读出。
    let target = out.prepare(root, &[world_path]);
    let data = load_world(world_path).map_err(|err| (2, format!("读取世界失败：{err}")))?;
    let manifest_path = root.join("project.xgc");
    let project = read_native_manifest(&manifest_path, "xgc pack").map_err(|err| (2, err))?;
    let runtime = project
        .as_ref()
        .map_or_else(|| CookRuntime::standalone(root), native_runtime);
    let registered = project
        .map(|manifest| ProjectSession::from_manifest(&manifest_path, manifest))
        .transpose()
        .map_err(|err| (2, err.to_string()))?;
    let file = registered
        .as_ref()
        .map(|session| session.scene_file_at(world_path))
        .transpose()
        .map_err(|err| (2, err.to_string()))?
        .flatten();
    let project_watermark = registered.as_ref().map(|s| s.manifest().next_entity_id);
    let (catalog, next_entity_id) = if let (Some(session), Some(file)) = (&registered, file) {
        let manifest = session.manifest();
        let source = &manifest.scene_catalog;
        let next = manifest.next_entity_id;
        check_project_watermark(&file.world, &data, next).map_err(|err| (2, err))?;
        let entry = if file.world == session.entry_scene() {
            source.entry_scene.clone()
        } else {
            file.scene.clone()
        };
        let build_order = source
            .build_order
            .iter()
            .filter(|raw| source.find_scene(raw).ok().flatten() == Some(file))
            .cloned()
            .collect();
        (
            SceneCatalog {
                entry_scene: entry,
                build_order,
                files: vec![file.clone()],
            },
            next,
        )
    } else {
        let name = world_path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| (2, "世界文件需要 UTF-8 文件名".into()))?;
        let name = normalize_project_relative(name).map_err(|err| (2, err.to_string()))?;
        let next = data
            .entities
            .iter()
            .filter_map(|entity| entity.id.raw().checked_add(1))
            .fold(data.next_id.max(1), u64::max);
        (SceneCatalog::from_world_paths(&name, [&name]), next)
    };
    let scene = catalog.files[0].scene.clone();
    publish_pack(
        target,
        out,
        PackInput {
            runtime,
            catalog,
            project_watermark,
            next_entity_id,
            worlds: BTreeMap::from([(scene, data)]),
            require_dependencies: false,
            components: None,
            native_plugins: Vec::new(),
            native_files: BTreeMap::new(),
        },
    )
}

fn check_project_watermark(world: &str, data: &WorldData, next: u64) -> Result<(), String> {
    if data.next_id > next {
        return Err(format!(
            "{world}：文件 ID 水位 {} 超出项目 next_entity_id {next}",
            data.next_id
        ));
    }
    if let Some(entity) = data.entities.iter().find(|entity| entity.id.raw() >= next) {
        return Err(format!(
            "{world}：实体 ID {} 未低于项目 next_entity_id {next}",
            entity.id
        ));
    }
    Ok(())
}

struct PackInput<'a> {
    runtime: CookRuntime,
    catalog: SceneCatalog,
    next_entity_id: u64,
    project_watermark: Option<u64>,
    worlds: BTreeMap<String, WorldData>,
    require_dependencies: bool,
    components: Option<&'a ProjectComponents>,
    native_plugins: Vec<NativePluginDeclaration>,
    native_files: BTreeMap<String, Vec<u8>>,
}

fn publish_pack(
    target: Result<PackTarget, String>,
    out: Destination<'_>,
    input: PackInput<'_>,
) -> CommandResult {
    let failed = |err| (1, format!("烹饪失败：{err}"));
    let target = target
        .map_err(failed)?
        .with_surface_validation(xgc_render::validate_project_surfaces);
    let PackInput {
        runtime,
        mut catalog,
        next_entity_id,
        project_watermark,
        worlds,
        require_dependencies,
        components,
        native_plugins,
        native_files,
    } = input;
    for file in &mut catalog.files {
        file.world = cooked_world_path(&file.world).map_err(failed)?;
    }
    let count = catalog.files.len();
    let search = SearchPaths::new(&runtime.search_paths);
    let builtins;
    let registry = match components {
        Some(components) => components.registry(),
        None => {
            builtins = builtin_registry();
            &builtins
        }
    };
    let mut prefabs = PrefabInputs::new(project_watermark);
    if project_watermark.is_some() {
        for (name, data) in &worlds {
            for row in &data.entities {
                prefabs.owners.insert(row.id, PathBuf::from(name));
            }
        }
    }
    let prefabs = std::cell::RefCell::new(prefabs);
    let (manifest, warning) = xgc_asset::pack_project(
        &target,
        runtime,
        CookContent::Playable {
            next_entity_id,
            scene_catalog: catalog,
            native_plugins,
        },
        native_files,
        |root, catalog, checked| {
            let assets = xgc_asset::AssetPaths::new(root, Default::default(), None);
            let mut paths = BTreeSet::new();
            for (scene, data) in &worlds {
                paths.extend(
                    referenced_paths(root, data, catalog, &search, registry, require_dependencies)
                        .map_err(|err| format!("场景 {scene}：{err}"))?,
                );
                if xgc_host::cells::has_streaming_source(data) {
                    let mut world =
                        components.map_or_else(World::new, ProjectComponents::create_world);
                    world.restore_world_data(data)?;
                    let next = project_watermark.ok_or("流送场景需要原生项目水位")?;
                    let mut owners = prefabs.borrow_mut();
                    let files =
                        xgc_host::cells::inspect_cells(&assets, &mut world, next, |path, unit| {
                            check_project_watermark(path, unit, next)?;
                            for row in &unit.entities {
                                if let Some(first) = owners.owners.insert(row.id, path.into()) {
                                    return Err(format!(
                                        "{path}：实体 ID {} 已出现在 {}",
                                        row.id,
                                        first.display()
                                    ));
                                }
                            }
                            paths.extend(
                                referenced_paths(root, unit, catalog, &search, registry, true)
                                    .map_err(|e| format!("分区 {path}：{e}"))?,
                            );
                            Ok(())
                        })
                        .map_err(|e| format!("场景 {scene}：{e}"))?;
                    checked.extend(files);
                }
            }
            Ok(paths)
        },
        |root, catalog, path| {
            read_prefab_dependencies(
                root,
                catalog,
                path,
                &search,
                registry,
                &mut prefabs.borrow_mut(),
                require_dependencies,
            )
        },
        |file, path| {
            let world = components.map_or_else(World::new, ProjectComponents::create_world);
            write_and_check_world(path, &worlds[&file.scene], world)
                .map_err(|err| format!("场景 {}：{err}", file.scene))
        },
    )
    .map_err(failed)?;
    if let Some(warning) = warning {
        eprintln!("{warning}");
    }
    out.report(
        "pack",
        format_args!("{} 个文件（含 {count} 个 XGCB 世界）", manifest.files.len()),
    );
    Ok(())
}

fn write_and_check_world(path: &Path, data: &WorldData, mut world: World) -> Result<(), String> {
    save_world_binary(path, data).map_err(|err| format!("写入二进制 cooked world 失败：{err}"))?;
    let binary =
        load_world_binary(path).map_err(|err| format!("校验二进制 cooked world 失败：{err}"))?;
    if &binary != data {
        return Err("源场景与二进制世界内容不同".into());
    }
    world
        .restore_world_data(&binary)
        .map_err(|err| format!("恢复 cooked world 失败：{err}"))
}

pub fn run_cooked(mut args: impl Iterator<Item = String>) -> ExitCode {
    let Some(dir) = args.next() else {
        return command_result(Err((
            2,
            "用法：xgc run-cooked <输出目录> [帧数] [--scene 场景] [--publisher <公钥hex> <签名文件>] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…".into(),
        )));
    };
    command_result(run_package(Path::new(&dir), args))
}

fn run_package(dir: &Path, mut args: impl Iterator<Item = String>) -> CommandResult {
    let mut frames = None;
    let mut scene = None;
    let mut publisher_args = None;
    let mut grants = Vec::<NativePluginGrant>::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scene" if scene.is_none() => {
                scene = Some(args.next().ok_or_else(|| (2, "--scene 缺少场景".into()))?);
            }
            "--publisher" => {
                if publisher_args.is_some() {
                    return Err((2, "--publisher 只能指定一次".into()));
                }
                let Some(pair) = args.next().zip(args.next()) else {
                    return Err((2, "--publisher 需要公钥和签名文件".into()));
                };
                publisher_args = Some(pair);
            }
            "--trust-native-plugin" => {
                let value = args
                    .next()
                    .ok_or_else(|| (2, "--trust-native-plugin 需要 DLL 和描述的 SHA-256".into()))?;
                grants.push(
                    value
                        .parse()
                        .map_err(|err| (2, format!("--trust-native-plugin：{err}")))?,
                );
            }
            _ if frames.is_none() => {
                frames = Some(arg.parse::<u64>().map_err(|_| (2, "帧数不是整数".into()))?);
            }
            _ => return Err((2, format!("无法识别的 run-cooked 参数：{arg}"))),
        }
    }
    // 参数全部解析后再读签名。即使首个文件不存在，重复给出的信任依据也应报告用法错误。
    let proof = publisher_args
        .map(|(public, signature)| publisher::read(&public, &signature))
        .transpose()?;
    let (session, scene) =
        CookedSession::open(dir, scene.as_deref(), proof.as_ref()).map_err(|err| match err {
            CookedOpenError::Verification(differences) => (1, differences.join("\n")),
            err => (2, err.to_string()),
        })?;
    let frames = frames.unwrap_or(60);
    let world = session.restore_world().map_err(|err| (2, err))?;
    // SAFETY: 只用启动者显式给出的 CLI 许可；不能从已经通过校验的包构造许可。
    let trust = unsafe { NativePluginTrust::from_explicit_grants(&grants) };
    let (mut runner, _, _) = session
        .runner(world, scene, trust, false, xgc_store::DataScope::Automation)
        .map_err(|err| (1, err))?;
    drop(session);
    for _ in 0..frames {
        runner.step().map_err(|err| (2, err))?;
    }
    let world = runner.world();
    println!(
        "run-cooked: frames={frames} entities={} scripts={} hash={:016x}",
        world.len(),
        runner.script_count(),
        world.state_hash()
    );
    Ok(())
}

// 校验与发布必须消费同一批原文。继承层共享来源，但挂载映射和新增行属于当前文件。
#[derive(Default)]
struct PrefabInputs {
    bytes: BTreeMap<PathBuf, Vec<u8>>,
    owners: BTreeMap<xgc_base::EntityId, PathBuf>,
    watermark: Option<u64>,
}

impl PrefabInputs {
    fn new(watermark: Option<u64>) -> Self {
        Self {
            watermark,
            ..Self::default()
        }
    }
}

fn read_prefab_dependencies(
    root: &Path,
    catalog: &AssetCatalog,
    path: &Path,
    search: &SearchPaths,
    registry: &Registry,
    prefabs: &mut PrefabInputs,
    require_dependencies: bool,
) -> Result<PrefabDependencies, String> {
    let prefab = resolve_prefab(
        root,
        path,
        registry,
        |reference| catalog.resolve_unique(reference).map(Path::to_path_buf),
        |path| catalog.unique_reference_for_path(path),
        |path| match prefabs.bytes.entry(path.to_path_buf()) {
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
    if let Some(next) = prefabs.watermark {
        check_project_watermark(&path.display().to_string(), &prefab.world, next)?;
    }
    for id in prefab.owned {
        if let Some(first) = prefabs.owners.insert(id, path.to_path_buf()) {
            return Err(format!(
                "{}：实体 ID {id} 已出现在 {}",
                path.display(),
                first.display()
            ));
        }
    }
    let mut paths = referenced_paths(
        root,
        &prefab.world,
        catalog,
        search,
        registry,
        require_dependencies,
    )
    .map_err(|err| format!("预制体 {}：{err}", path.display()))?;
    let mut layers = prefab.layers.into_iter();
    let bytes = layers.next().expect("解析结果包含目标预制体").bytes;
    for layer in layers {
        let relative = project_relative(root, &layer.path)
            .ok_or_else(|| format!("预制体基资产 {} 不是可组包的项目路径", layer.path.display()))?;
        paths.insert(relative);
    }
    Ok(PrefabDependencies {
        paths,
        bytes,
        next_entity_id: prefab.world.next_id,
    })
}

fn referenced_paths(
    root: &Path,
    data: &WorldData,
    catalog: &AssetCatalog,
    search: &SearchPaths,
    registry: &Registry,
    require_dependencies: bool,
) -> Result<BTreeSet<String>, String> {
    let mut keep = BTreeSet::new();
    let direct = SearchPaths::default();
    for entity in &data.entities {
        for component in &entity.components {
            let Some(schema) = registry.get(component.component) else {
                continue;
            };
            let mut failure = None;
            schema.visit_asset_references(&component.fields, |kind, field, reference| {
                if failure.is_some()
                    || reference.is_empty()
                    || (kind == AssetKind::Model
                        && reference.starts_with("builtin://")
                        && xgc_render::builtin_mesh(reference).is_some())
                {
                    return;
                }
                let search = if kind.uses_search_paths() {
                    search
                } else {
                    &direct
                };
                let path = resolve_read_path(root, reference, search, Some(catalog))
                    .map_err(|err| err.to_string())
                    .and_then(|path| {
                        project_relative(root, &path).ok_or_else(|| "不是可组包的项目路径".into())
                    });
                match path {
                    Ok(relative) => {
                        keep.insert(relative);
                    }
                    Err(err) if require_dependencies => {
                        failure = Some(format!(
                            "实体 {} {}.{field} {reference}：{err}",
                            entity.id, schema.name
                        ));
                    }
                    Err(_) => {}
                }
            });
            if let Some(err) = failure {
                return Err(err);
            }
        }
    }
    Ok(keep)
}

fn project_relative(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?.to_str()?;
    normalize_project_relative(relative).ok()
}
