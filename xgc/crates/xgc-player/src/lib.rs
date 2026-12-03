//! XGC 独立播放器核心：从原生项目或 cooked 目录加载世界并驱动脚本。

use std::path::{Path, PathBuf};

use xgc_asset::{AssetPaths, CookRuntime};
use xgc_host::{asset_paths, ScriptedRunner};
use xgc_render::{RenderQuality, RenderSettings};
use xgc_sim::InputMap;
use xgc_store::{load_world, ProjectSession, SceneFile};
use xgc_world::{World, WorldData};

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

/// 原生项目可以按清单登记名或唯一文件名主干选场景。
pub fn load_world_dir_scene(path: &Path, scene: Option<&str>) -> Result<WorldData, String> {
    Ok(load_scene(path, scene)?.data)
}

struct LoadedScene {
    data: WorldData,
    source: SceneSource,
}

impl LoadedScene {
    fn runner(&self) -> Result<(ScriptedRunner, xgc_render::MeshCache), String> {
        let mut world = World::new();
        world
            .restore_world_data(&self.data)
            .map_err(|err| format!("恢复世界失败：{err}"))?;
        match &self.source {
            SceneSource::Project { session, .. } => {
                world.set_collision_layers(&session.manifest().layers);
            }
            SceneSource::Cooked {
                runtime: Some(runtime),
                ..
            } => world.set_collision_layers(&runtime.layers),
            SceneSource::Cooked { runtime: None, .. } => {}
        }
        let (mut runner, meshes) = ScriptedRunner::with_assets(world, self.source.asset_paths());
        if let SceneSource::Project { session, scene } = &self.source {
            let session = session.clone();
            runner.set_scene_source(
                session.manifest().scene_catalog.clone(),
                scene.clone(),
                session.manifest().next_entity_id,
                move |file| {
                    session
                        .load_scene(&file.world)
                        .map_err(|err| err.to_string())
                },
            );
        }
        Ok((runner, meshes))
    }
}

enum SceneSource {
    Project {
        session: Box<ProjectSession>,
        scene: String,
    },
    Cooked {
        root: PathBuf,
        runtime: Option<Box<CookRuntime>>,
    },
}

impl SceneSource {
    fn root(&self) -> &Path {
        match self {
            Self::Project {
                session: project, ..
            } => project.root(),
            Self::Cooked { root, .. } => root,
        }
    }

    fn render_settings(&self) -> (RenderSettings, RenderQuality) {
        match self {
            Self::Project {
                session: project, ..
            } => {
                let manifest = project.manifest();
                (manifest.render, manifest.quality)
            }
            Self::Cooked { runtime, .. } => {
                runtime.as_ref().map_or_else(Default::default, |runtime| {
                    (runtime.render, runtime.quality)
                })
            }
        }
    }

    fn input_map(&self) -> Result<Option<InputMap>, String> {
        match self {
            Self::Project {
                session: project, ..
            } => project
                .input_path()
                .map_err(|err| format!("读取项目输入映射失败：{err}"))?
                .as_deref()
                .map(InputMap::load)
                .transpose(),
            Self::Cooked {
                root,
                runtime: Some(runtime),
            } => runtime
                .input
                .as_deref()
                .map(|input| InputMap::load(&root.join(input)))
                .transpose(),
            Self::Cooked {
                root,
                runtime: None,
            } => Ok(InputMap::load(&root.join("input.ron")).ok()),
        }
    }

    fn asset_paths(&self) -> AssetPaths {
        let search: &[String] = match self {
            Self::Project {
                session: project, ..
            } => &project.manifest().search_paths,
            Self::Cooked { runtime, .. } => runtime
                .as_ref()
                .map_or(&[][..], |runtime| runtime.search_paths.as_slice()),
        };
        asset_paths(Some(self.root()), search)
    }
}

fn load_scene(path: &Path, scene: Option<&str>) -> Result<LoadedScene, String> {
    if path.file_name().is_some_and(|name| name == "project.xgc")
        || path.join("project.xgc").exists()
    {
        let project = ProjectSession::open(path).map_err(|err| format!("读取项目失败：{err}"))?;
        let (world_path, scene) = match scene {
            Some(name) => {
                let file = resolve_scene_name(&project, name)?;
                (file.world.as_str(), file.scene.clone())
            }
            None => (
                project.entry_scene(),
                project.manifest().scene_catalog.entry_scene.clone(),
            ),
        };
        let data = project
            .load_scene(world_path)
            .map_err(|err| format!("读取场景 {world_path} 失败：{err}"))?;
        return Ok(LoadedScene {
            data,
            source: SceneSource::Project {
                session: Box::new(project),
                scene,
            },
        });
    }
    let dir = path;
    if scene.is_some() {
        return Err("cooked 目录没有场景清单，不能按名字选择场景".to_string());
    }
    let manifest = xgc_asset::verify_manifest(dir)
        .map_err(|differences| format!("cooked 文件校验失败：{}", differences.join("；")))?;
    let binary = dir.join("world.xgcb");
    let data = if binary.exists() {
        xgc_store::load_world_binary(&binary)
    } else {
        load_world(&dir.join("world.json"))
    }
    .map_err(|err| format!("读取 cooked world 失败：{err}"))?;
    Ok(LoadedScene {
        data,
        source: SceneSource::Cooked {
            root: dir.to_path_buf(),
            runtime: manifest.map(|manifest| Box::new(manifest.runtime)),
        },
    })
}

/// 场景选择优先匹配完整世界路径，其次匹配脚本路径，最后尝试唯一文件名主干。
fn resolve_scene_name<'a>(
    session: &'a ProjectSession,
    requested: &str,
) -> Result<&'a SceneFile, String> {
    let catalog = &session.manifest().scene_catalog;
    if let Some(file) = catalog
        .find_world(requested)
        .or_else(|| catalog.find_scene(requested).ok().flatten())
    {
        return Ok(file);
    }
    let mut matches = catalog.files.iter().filter(|file| {
        Path::new(&file.world)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem == requested)
    });
    match (matches.next(), matches.next()) {
        (Some(file), None) => Ok(file),
        (Some(_), Some(_)) => Err(format!(
            "场景名 {requested} 匹配到多个文件，请写清单里的完整路径"
        )),
        _ => Err(format!(
            "项目清单里没有场景 {requested}；已登记：{}",
            catalog
                .files
                .iter()
                .map(|file| file.world.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

pub fn run_cooked(dir: &Path, frames: u64) -> Result<PlayerStats, String> {
    run_cooked_scene(dir, frames, None)
}

/// 固定 60Hz 跑指定帧数。场景选择仅适用于原生项目。
pub fn run_cooked_scene(
    path: &Path,
    frames: u64,
    scene: Option<&str>,
) -> Result<PlayerStats, String> {
    let loaded = load_scene(path, scene)?;
    let (runner, _) = loaded.runner()?;
    run_headless_steps(runner, frames, |_, _| {}, |_, _| {})
}

fn run_headless_steps(
    mut runner: ScriptedRunner,
    frames: u64,
    mut before_step: impl FnMut(&mut ScriptedRunner, u64),
    mut observe: impl FnMut(u64, &ScriptedRunner),
) -> Result<PlayerStats, String> {
    for frame in 0..frames {
        before_step(&mut runner, frame);
        let advanced = runner.step()?;
        observe(advanced, &runner);
    }
    let world = runner.world();
    Ok(PlayerStats {
        frames,
        entities: world.len(),
        scripts: runner.script_count(),
        state_hash: world.state_hash(),
    })
}
