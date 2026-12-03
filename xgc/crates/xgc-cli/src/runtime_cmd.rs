//! CLI 运行宿主：世界恢复后统一驱动固定步系统与脚本。

use std::path::Path;
use std::process::ExitCode;

use xgc_asset::CookRuntime;
use xgc_host::{asset_paths, ScriptedRunner};
use xgc_store::{load_project, save_snapshot, ProjectManifest, ProjectSession, StoreError};
use xgc_world::World;

use crate::world_cmd::{load_world_state, parse_frames};

/// 单世界可以没有清单，存在清单时把读盘和格式错误交还给调用方。
fn read_native_manifest(path: &Path) -> Result<Option<ProjectManifest>, String> {
    match load_project(path) {
        Ok(manifest) => Ok(Some(manifest)),
        Err(StoreError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("读取项目清单失败：{err}")),
    }
}

fn native_runtime(manifest: &ProjectManifest) -> CookRuntime {
    CookRuntime {
        search_paths: manifest.search_paths.clone(),
        input: manifest.input.clone(),
        render: manifest.render,
        quality: manifest.quality,
        layers: manifest.layers.clone(),
    }
}

pub(crate) fn load_native_runtime(root: &Path) -> Result<Option<CookRuntime>, String> {
    Ok(read_native_manifest(&root.join("project.xgc"))?
        .as_ref()
        .map(native_runtime))
}

pub(crate) fn load_runtime(root: &Path) -> Result<Option<CookRuntime>, String> {
    if let Some(runtime) = load_native_runtime(root)? {
        return Ok(Some(runtime));
    }
    load_cooked_runtime(root)
}

fn load_cooked_runtime(root: &Path) -> Result<Option<CookRuntime>, String> {
    xgc_asset::verify_manifest(root)
        .map(|manifest| manifest.map(|manifest| manifest.runtime))
        .map_err(|differences| format!("cooked 文件校验失败：{}", differences.join("；")))
}

pub(crate) fn scripted_runner(
    world: World,
    root: &Path,
    world_path: Option<&Path>,
) -> Result<ScriptedRunner, String> {
    let path = root.join("project.xgc");
    let Some(manifest) = read_native_manifest(&path)? else {
        let runtime = load_cooked_runtime(root)?.unwrap_or_default();
        return Ok(runner_with_runtime(world, root, &runtime));
    };
    let mut runner = runner_with_runtime(world, root, &native_runtime(&manifest));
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
    Ok(runner)
}

pub(crate) fn runner_with_runtime(
    mut world: World,
    root: &Path,
    runtime: &CookRuntime,
) -> ScriptedRunner {
    world.set_collision_layers(&runtime.layers);
    let assets = asset_paths(Some(root), &runtime.search_paths);
    ScriptedRunner::with_assets(world, assets).0
}

/// 粒子运行态不落进 `WorldData`；截图宿主要拿最终四边形，而普通 headless 宿主只丢掉它。
pub(crate) fn advance_world_with_particles(
    world: World,
    assets_root: &Path,
    world_path: Option<&Path>,
    frames: u64,
) -> Result<(World, Vec<xgc_world::ParticleQuad>), String> {
    if frames == 0 {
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
