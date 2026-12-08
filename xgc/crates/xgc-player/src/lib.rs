//! XGC 独立播放器核心：从原生项目或 cooked 目录加载世界并驱动脚本。

use std::path::Path;

use xgc_host::{asset_paths, CookedOpenError, CookedSession, ScriptedRunner};
use xgc_render::{RenderQuality, RenderSettings};
use xgc_sim::InputMap;
use xgc_store::ProjectSession;
use xgc_world::{World, WorldData};

pub mod replay;
mod view;
pub mod window;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerStats {
    pub frames: u64,
    pub entities: usize,
    pub scripts: usize,
    pub state_hash: u64,
}

/// 从项目目录、`project.xgc` 或 cooked 目录读取入口场景。
pub fn load_world_dir(path: &Path) -> Result<WorldData, String> {
    load_world_dir_scene(path, None)
}

/// 原生项目和游戏包都可以按清单登记名或唯一文件名主干选场景。
pub fn load_world_dir_scene(path: &Path, scene: Option<&str>) -> Result<WorldData, String> {
    Ok(load_scene(path, scene)?.data)
}

struct LoadedScene {
    data: WorldData,
    source: SceneSource,
    scene: String,
}

impl LoadedScene {
    fn runner(&self) -> Result<(ScriptedRunner, xgc_render::MeshCache), String> {
        let mut world = World::new();
        world
            .restore_world_data(&self.data)
            .map_err(|err| format!("恢复世界失败：{err}"))?;
        let session = match &self.source {
            SceneSource::Project(session) => session,
            SceneSource::Cooked(session) => return Ok(session.runner(world, self.scene.clone())),
        };
        let manifest = session.manifest();
        world.set_collision_layers(&manifest.layers);
        let assets = asset_paths(Some(session.root()), &manifest.search_paths);
        let (mut runner, meshes) = ScriptedRunner::with_assets(world, assets);
        let catalog = manifest.scene_catalog.clone();
        let next_entity_id = manifest.next_entity_id;
        let session = session.clone();
        runner.set_scene_source(catalog, self.scene.clone(), next_entity_id, move |file| {
            session
                .load_scene(&file.world)
                .map_err(|err| err.to_string())
        });
        Ok((runner, meshes))
    }
}

enum SceneSource {
    Project(Box<ProjectSession>),
    Cooked(CookedSession),
}

impl SceneSource {
    fn root(&self) -> &Path {
        match self {
            Self::Project(project) => project.root(),
            Self::Cooked(session) => session.root(),
        }
    }

    fn render_settings(&self) -> (RenderSettings, RenderQuality) {
        match self {
            Self::Project(project) => {
                let manifest = project.manifest();
                (manifest.render, manifest.quality)
            }
            Self::Cooked(session) => {
                let runtime = session.runtime();
                (runtime.render, runtime.quality)
            }
        }
    }

    fn input_map(&self) -> Result<Option<InputMap>, String> {
        match self {
            Self::Project(project) => project
                .input_path()
                .map_err(|err| format!("读取项目输入映射失败：{err}"))?
                .as_deref()
                .map(InputMap::load)
                .transpose(),
            Self::Cooked(session) => session.input_map(),
        }
    }
}

fn load_scene(path: &Path, scene: Option<&str>) -> Result<LoadedScene, String> {
    if path.file_name().is_some_and(|name| name == "project.xgc")
        || path.join("project.xgc").exists()
    {
        let project = ProjectSession::open(path).map_err(|err| format!("读取项目失败：{err}"))?;
        let manifest = project.manifest();
        manifest
            .require_no_native_plugins("xgc-player")
            .map_err(|err| err.to_string())?;
        let (file, identity) = manifest.scene_catalog.select(scene)?;
        let data = project
            .load_scene(&file.world)
            .map_err(|err| format!("读取场景 {} 失败：{err}", file.world))?;
        return Ok(LoadedScene {
            data,
            scene: identity.to_owned(),
            source: SceneSource::Project(Box::new(project)),
        });
    }
    let session = CookedSession::open(path).map_err(|err| match err {
        CookedOpenError::Verification(_) => format!("cooked 文件校验失败：{err}"),
        _ => err.to_string(),
    })?;
    let (data, scene) = session.load_start(scene)?;
    Ok(LoadedScene {
        data,
        scene,
        source: SceneSource::Cooked(session),
    })
}

pub fn run_cooked(dir: &Path, frames: u64) -> Result<PlayerStats, String> {
    run_cooked_scene(dir, frames, None)
}

/// 选择登记场景后以固定 60 Hz 执行指定帧数。
pub fn run_cooked_scene(
    path: &Path,
    frames: u64,
    scene: Option<&str>,
) -> Result<PlayerStats, String> {
    let loaded = load_scene(path, scene)?;
    let (runner, _) = loaded.runner()?;
    run_headless_steps(runner, frames, |runner, _| runner.step().map(|_| ()))
}

fn run_headless_steps(
    mut runner: ScriptedRunner,
    frames: u64,
    mut step: impl FnMut(&mut ScriptedRunner, u64) -> Result<(), String>,
) -> Result<PlayerStats, String> {
    for frame in 1..=frames {
        step(&mut runner, frame)?;
    }
    Ok(player_stats(&runner, frames))
}

fn player_stats(runner: &ScriptedRunner, frames: u64) -> PlayerStats {
    let world = runner.world();
    PlayerStats {
        frames,
        entities: world.len(),
        scripts: runner.script_count(),
        state_hash: world.state_hash(),
    }
}
