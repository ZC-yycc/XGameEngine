//! XGC 独立播放器核心：从原生项目或 cooked 目录加载世界并驱动脚本。

use std::path::Path;

pub use xgc_host::native::NativePluginTrust;
use xgc_host::{asset_paths, project_input_map, CookedOpenError, CookedSession, ScriptedRunner};
use xgc_render::{MeshCache, RenderQuality, RenderSettings};
use xgc_sim::InputMap;
use xgc_store::ProjectSession;
use xgc_world::{World, WorldData};

#[cfg(all(test, windows))]
mod native_evidence;
pub mod replay;
#[cfg(test)]
mod static_city_load;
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
    match load_scene(path, scene)?.source {
        SceneSource::Project(_, text) => {
            xgc_store::decode_world_json(text.as_bytes()).map_err(|err| err.to_string())
        }
        SceneSource::Cooked(session) => session.entry_data(),
    }
}

struct LoadedScene {
    source: SceneSource,
    scene: String,
}

struct PlayingScene {
    runner: ScriptedRunner,
    meshes: MeshCache,
    input: Option<InputMap>,
}

impl LoadedScene {
    fn runner(
        &self,
        trust: NativePluginTrust<'_>,
        uses_input: bool,
    ) -> Result<PlayingScene, String> {
        let (session, text) = match &self.source {
            SceneSource::Project(session, text) => (session, text),
            SceneSource::Cooked(session) => {
                let world = session.restore_world()?;
                let (runner, meshes, input) =
                    session.runner(world, self.scene.clone(), trust, uses_input)?;
                return Ok(PlayingScene {
                    runner,
                    meshes,
                    input,
                });
            }
        };
        let manifest = session.manifest();
        let mut world = if manifest.native_plugins.is_empty() {
            World::new()
        } else {
            session.project_components().create_world()
        };
        xgc_store::restore_world_json(&mut world, text)
            .map_err(|err| format!("恢复世界失败：{err}"))?;
        // 有原生代码时，即使无头不采样输入也要先拒绝坏映射，不能先执行 DLL 初始化。
        let input = if uses_input || !manifest.native_plugins.is_empty() {
            project_input_map(session)?
        } else {
            None
        };
        world.set_collision_layers(&manifest.layers);
        let assets = asset_paths(Some(session.root()), &manifest.search_paths);
        let (mut runner, meshes) = ScriptedRunner::with_assets(world, assets);
        trust.attach_project(&mut runner, session)?;
        let catalog = manifest.scene_catalog.clone();
        let next_entity_id = manifest.next_entity_id;
        let session = session.clone();
        runner.set_scene_source(catalog, self.scene.clone(), next_entity_id, move |file| {
            session
                .load_scene(&file.world)
                .map_err(|err| err.to_string())
        });
        Ok(PlayingScene {
            runner,
            meshes,
            input,
        })
    }
}

enum SceneSource {
    Project(Box<ProjectSession>, String),
    Cooked(CookedSession),
}

impl SceneSource {
    fn root(&self) -> &Path {
        match self {
            Self::Project(project, _) => project.root(),
            Self::Cooked(session) => session.root(),
        }
    }

    fn render_settings(&self) -> (RenderSettings, RenderQuality) {
        match self {
            Self::Project(project, _) => {
                let manifest = project.manifest();
                (manifest.render, manifest.quality)
            }
            Self::Cooked(session) => {
                let runtime = session.runtime();
                (runtime.render, runtime.quality)
            }
        }
    }
}

fn load_scene(path: &Path, scene: Option<&str>) -> Result<LoadedScene, String> {
    if path.file_name().is_some_and(|name| name == "project.xgc")
        || path.join("project.xgc").exists()
    {
        let project = ProjectSession::open(path).map_err(|err| format!("读取项目失败：{err}"))?;
        let (file, identity) = project.manifest().scene_catalog.select(scene)?;
        let text = project
            .read_scene_text(&file.world)
            .map_err(|err| format!("读取场景 {} 失败：{err}", file.world))?;
        return Ok(LoadedScene {
            scene: identity.to_owned(),
            source: SceneSource::Project(Box::new(project), text),
        });
    }
    let (session, scene) = CookedSession::open(path, scene).map_err(|err| match err {
        CookedOpenError::Verification(_) => format!("cooked 文件校验失败：{err}"),
        _ => err.to_string(),
    })?;
    Ok(LoadedScene {
        scene,
        source: SceneSource::Cooked(session),
    })
}

/// 选择登记场景后以固定 60 Hz 执行指定帧数，支持项目和 cooked 目录。
pub fn run_headless(
    path: &Path,
    frames: u64,
    scene: Option<&str>,
    trust: NativePluginTrust<'_>,
) -> Result<PlayerStats, String> {
    let loaded = load_scene(path, scene)?;
    let PlayingScene { runner, .. } = loaded.runner(trust, false)?;
    drop(loaded);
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
