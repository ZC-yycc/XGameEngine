//! CLI 运行宿主：世界恢复后统一驱动固定步系统与脚本。

use std::path::Path;
use std::process::ExitCode;

use xgc_asset::{AssetPaths, CookRuntime, SearchPaths};
use xgc_host::{asset_paths, ScriptedRunner};
use xgc_store::{load_project, save_snapshot, ProjectManifest, ProjectSession, StoreError};
use xgc_world::World;

use crate::world_cmd::{load_world_state, parse_frames};

/// 这些运行入口不承载原生插件，不能只读取渲染与脚本配置后丢掉插件声明。
pub(crate) fn read_native_manifest(
    path: &Path,
    operation: &str,
) -> Result<Option<ProjectManifest>, String> {
    match load_project(path) {
        Ok(manifest) => {
            manifest
                .require_no_native_plugins(operation)
                .map_err(|err| err.to_string())?;
            Ok(Some(manifest))
        }
        Err(StoreError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("读取项目清单失败：{err}")),
    }
}

pub(crate) fn native_runtime(manifest: &ProjectManifest) -> CookRuntime {
    CookRuntime {
        game_id: Some(manifest.game_id.clone()),
        search_paths: manifest.search_paths.clone(),
        shaders: manifest
            .content
            .shaders
            .clone()
            .filter(|s| !s.trim().is_empty()),
        input: manifest.input.clone(),
        render: manifest.render,
        quality: manifest.quality,
        layers: manifest.layers.clone(),
    }
}

pub(crate) fn load_native_runtime(
    root: &Path,
    operation: &str,
) -> Result<Option<CookRuntime>, String> {
    Ok(read_native_manifest(&root.join("project.xgc"), operation)?
        .as_ref()
        .map(native_runtime))
}

/// 交给截图渲染的配置和资产必须来自同一次验包，不能再扫描一次磁盘生成目录。
pub(crate) fn load_runtime(root: &Path) -> Result<(Option<CookRuntime>, AssetPaths), String> {
    let runtime = load_native_runtime(root, "xgc 渲染")?;
    if runtime.is_none() {
        if let Some((runtime, assets)) = load_cooked_runtime(root)? {
            return Ok((Some(runtime), assets));
        }
    }
    let search = runtime
        .as_ref()
        .map_or_else(SearchPaths::default, |runtime| {
            SearchPaths::new(&runtime.search_paths)
        });
    let catalog = xgc_asset::scan(root).map_err(|err| format!("扫描资产失败：{err}"))?;
    let assets = AssetPaths::new(root, search, Some(catalog))
        .with_shader_root(runtime.as_ref().and_then(|v| v.shaders.as_deref()));
    Ok((runtime, assets))
}

/// 离线入口使用工程绑定与默认语言，避免截图受当前玩家改键影响。
pub(crate) fn automation_text(
    assets: &AssetPaths,
    input: impl FnOnce() -> Result<Option<xgc_sim::InputMap>, String>,
) -> Result<xgc_asset::localization::GameText, String> {
    let mut text = xgc_asset::localization::GameText {
        catalog: xgc_asset::localization::TextCatalog::load(assets)?,
        ..Default::default()
    };
    if text.catalog.requires_input() {
        if let Some(map) = input()? {
            text.bindings = xgc_host::binding_labels(&map);
        }
        let errors = text.catalog.missing_bindings(&text.bindings);
        if !errors.is_empty() {
            return Err(errors.join("；"));
        }
    }
    Ok(text)
}

fn load_cooked_runtime(root: &Path) -> Result<Option<(CookRuntime, AssetPaths)>, String> {
    let package = xgc_asset::verify_manifest_with_file(root, None, |_| None)
        .map_err(|differences| format!("cooked 文件校验失败：{}", differences.join("；")))?;
    Ok(package.map(|package| {
        let (manifest, assets, _) = package.into_runtime();
        (manifest.runtime.clone(), assets)
    }))
}

pub(crate) fn scripted_runner(
    world: World,
    root: &Path,
    world_path: Option<&Path>,
) -> Result<ScriptedRunner, String> {
    let path = root.join("project.xgc");
    let Some(manifest) = read_native_manifest(&path, "xgc 运行")? else {
        let (runtime, assets) = load_cooked_runtime(root)?
            .unwrap_or_else(|| (CookRuntime::default(), asset_paths(Some(root), &[])));
        return Ok(runner_with_runtime(world, assets, &runtime));
    };
    let assets = asset_paths(Some(root), &manifest.search_paths);
    let mut runner = runner_with_runtime(world, assets, &native_runtime(&manifest));
    if let Some(path_in_project) = world_path {
        let session = ProjectSession::from_manifest(&path, manifest)
            .map_err(|err| format!("打开项目失败：{err}"))?;
        if let Some(file) = session
            .scene_file_at(path_in_project)
            .map_err(|err| err.to_string())?
        {
            let manifest = session.manifest();
            let catalog = &manifest.scene_catalog;
            let scene = if file.world == session.entry_scene() {
                &catalog.entry_scene
            } else {
                &file.scene
            };
            runner.set_scene_source(
                catalog.clone(),
                scene.clone(),
                manifest.next_entity_id,
                move |file| {
                    session
                        .load_scene(&file.world)
                        .map_err(|err| err.to_string())
                },
            );
        }
    }
    runner.prepare_streaming()?;
    Ok(runner)
}

fn runner_with_runtime(
    mut world: World,
    assets: AssetPaths,
    runtime: &CookRuntime,
) -> ScriptedRunner {
    world.set_collision_layers(&runtime.layers);
    let data = xgc_store::UserData::local(
        xgc_store::DataScope::Automation,
        runtime.game_id.as_ref(),
        assets.root(),
    );
    let mut runner = ScriptedRunner::with_assets(world, assets).0;
    runner.set_user_data(data);
    runner
}

/// 粒子运行态不落进 `WorldData`；截图宿主要拿最终四边形，而普通 headless 宿主只丢掉它。
pub(crate) fn advance_world_with_particles(
    world: World,
    assets_root: &Path,
    world_path: Option<&Path>,
    frames: u64,
) -> Result<(World, Vec<xgc_world::ParticleQuad>), String> {
    if frames == 0 {
        // 零步也是运行请求，不能给出一个看似已启动的原生插件项目快照。
        read_native_manifest(&assets_root.join("project.xgc"), "xgc 运行")?;
        return Ok((world, Vec::new()));
    }
    let mut runner = scripted_runner(world, assets_root, world_path)?;
    for _ in 0..frames {
        runner.step()?;
    }
    Ok(runner.into_parts())
}

pub(crate) fn run_scripts(
    world_path: Option<&str>,
    assets_root: Option<&str>,
    frames: Option<&str>,
    output: Option<&str>,
) -> ExitCode {
    let (Some(world_path), Some(assets_root)) = (world_path, assets_root) else {
        eprintln!("用法：xgc run-scripts <世界.json> <资产根> [帧数] [输出.json]");
        return ExitCode::from(2);
    };
    let frames: u64 = match parse_frames(frames) {
        Ok(frames) => frames,
        Err(code) => return code,
    };
    let world = match load_world_state(world_path) {
        Ok(world) => world,
        Err(code) => return code,
    };
    let world = match advance_world_with_particles(
        world,
        Path::new(assets_root),
        Some(Path::new(world_path)),
        frames,
    ) {
        Ok((world, _)) => world,
        Err(err) => {
            // `err` 已经带「第 N 帧运行失败：」前缀，再套一层会变成双层措辞。
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    let record = world.world_data();
    println!(
        "run-scripts: frames={frames} entities={} revision={} hash={:016x}",
        record.entities.len(),
        record.revision,
        world.state_hash()
    );
    if let Some(output) = output {
        if let Err(err) = save_snapshot(Path::new(output), &record) {
            eprintln!("写出世界失败：{err}");
            return ExitCode::from(2);
        }
        println!("已写出世界：{output}");
    }
    ExitCode::SUCCESS
}
