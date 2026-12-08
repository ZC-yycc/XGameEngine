//! XGC 独立播放器核心：从原生项目或 cooked 目录加载世界并驱动脚本。

use std::path::Path;

use xgc_host::native::{NativePlugins, PluginInput};
use xgc_host::{asset_paths, CookedOpenError, CookedSession, ScriptedRunner};
use xgc_render::{MeshCache, RenderQuality, RenderSettings};
use xgc_sim::InputMap;
use xgc_store::{NativePluginGrant, ProjectSession};
use xgc_world::{World, WorldData};

#[cfg(all(test, windows))]
mod native_evidence;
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

/// 本次启动者显式认可的二进制与原始描述摘要，不能从项目内容自行取得。
#[derive(Clone, Copy, Default)]
pub struct NativePluginTrust<'a>(&'a [NativePluginGrant]);

impl<'a> NativePluginTrust<'a> {
    /// # Safety
    /// 调用者须信任命中的 DLL、其初始化、依赖、ABI 代码及路径命名空间。
    /// 文件摘要只证明身份。不得用未经调用者明确授权的项目或外来输入构造许可。
    pub unsafe fn from_explicit_grants(grants: &'a [NativePluginGrant]) -> Self {
        Self(grants)
    }

    fn load(self, session: &ProjectSession) -> Result<Option<NativePlugins>, String> {
        if self.0.is_empty() && session.manifest().native_plugins.is_empty() {
            return Ok(None);
        }
        let verified = session
            .verified_native_plugins(self.0)
            .map_err(|err| format!("授权项目原生插件失败：{err}"))?;
        let inputs: Vec<_> = verified
            .iter()
            .map(|plugin| PluginInput {
                library: plugin.library_path(),
                library_sha256: plugin.library_sha256(),
                metadata: plugin.metadata_bytes(),
                verified_library: Some(plugin.library_file()),
            })
            .collect();
        // SAFETY: 许可由启动者显式给定，Store 已完整匹配并持有核验过的文件。
        unsafe { NativePlugins::load_trusted(&inputs) }
            .map(Some)
            .map_err(|err| format!("装载项目原生插件失败：{err}"))
    }
}

struct LoadedScene {
    data: WorldData,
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
        let mut world = match &self.source {
            SceneSource::Project(session) if !session.manifest().native_plugins.is_empty() => {
                session.project_components().create_world()
            }
            _ => World::new(),
        };
        world
            .restore_world_data(&self.data)
            .map_err(|err| format!("恢复世界失败：{err}"))?;
        let session = match &self.source {
            SceneSource::Project(session) => session,
            SceneSource::Cooked(session) => {
                if !trust.0.is_empty() {
                    return Err("cooked 目录不接受 --trust-native-plugin 原生插件授权".into());
                }
                let input = uses_input
                    .then(|| self.source.input_map())
                    .transpose()?
                    .flatten();
                let (runner, meshes) = session.runner(world, self.scene.clone());
                return Ok(PlayingScene {
                    runner,
                    meshes,
                    input,
                });
            }
        };
        let manifest = session.manifest();
        // 有原生代码时，即使无头不采样输入也要先拒绝坏映射，不能先执行 DLL 初始化。
        let input = (uses_input || !manifest.native_plugins.is_empty())
            .then(|| self.source.input_map())
            .transpose()?
            .flatten();
        let plugins = trust.load(session)?;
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
        if let Some(plugins) = &plugins {
            runner.set_native_plugins(plugins, |event| {
                eprintln!(
                    "native: {} entity={} hook={:?} {}",
                    event.component, event.entity, event.hook, event.message
                );
            })?;
        }
        Ok(PlayingScene {
            runner,
            meshes,
            input,
        })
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
        let (file, identity) = project.manifest().scene_catalog.select(scene)?;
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

/// 选择登记场景后以固定 60 Hz 执行指定帧数，支持项目和 cooked 目录。
pub fn run_headless(
    path: &Path,
    frames: u64,
    scene: Option<&str>,
    trust: NativePluginTrust<'_>,
) -> Result<PlayerStats, String> {
    let loaded = load_scene(path, scene)?;
    let PlayingScene { runner, .. } = loaded.runner(trust, false)?;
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
