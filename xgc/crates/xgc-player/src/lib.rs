//! XGC 独立播放器核心：从原生项目或 cooked 目录加载世界并驱动脚本。

use std::path::Path;

use xgc_asset::publisher::PublisherProof;
pub use xgc_host::native::NativePluginTrust;
use xgc_host::{asset_paths, project_input_map, CookedOpenError, CookedSession, ScriptedRunner};
use xgc_render::{MeshCache, RenderQuality, RenderSettings};
use xgc_sim::InputMap;
use xgc_store::ProjectSession;
use xgc_world::{World, WorldData};

#[cfg(test)]
mod crowd_load;
#[cfg(all(test, windows))]
mod native_evidence;
#[cfg(all(test, windows))]
#[path = "../../../tests/support/thread_time.rs"]
mod thread_time;

#[cfg(test)]
struct TestPluginGrant(xgc_store::NativePluginGrant);

#[cfg(test)]
impl TestPluginGrant {
    fn from_env() -> Self {
        Self(
            std::env::var("XGC_PLAYER_PLUGIN_TRUST")
                .expect("需要从可信构建单独提供行为插件授权")
                .parse()
                .expect("可信 DLL 和原始描述摘要对"),
        )
    }

    fn trust(&self) -> NativePluginTrust<'_> {
        // SAFETY: 仅限验收人显式启动的测试。授权从环境取得，不从被测项目或包读取。
        unsafe { NativePluginTrust::from_explicit_grants(std::slice::from_ref(&self.0)) }
    }
}

mod keys;
#[cfg(test)]
mod project_load;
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
        SceneSource::Project(project, file) => {
            project.load_scene(&file).map_err(|err| err.to_string())
        }
        SceneSource::Cooked(session) => session.entry_data(),
    }
}

struct LoadedScene {
    source: SceneSource,
    scene: String,
}

/// 指定发布者时，必须在建窗或创建回放目录前完成验签。后续直接消费同一次打开的
/// 清单和入口原文，不重新猜测目录类型。未指定时沿用各入口原有的加载及报错时机。
pub struct Launch<'a> {
    path: &'a Path,
    scene: Option<&'a str>,
    verified: Option<LoadedScene>,
}

impl<'a> Launch<'a> {
    /// 独立游戏只接受启动程序绑定的包，不按目录名或 project.xgc 推断其它入口。
    pub fn game(path: &'a Path, app: &xgc_asset::game::GameLaunch) -> Result<Self, String> {
        let archive = xgc_asset::game::Archive::open(path, Some(app))?;
        let (session, scene) =
            CookedSession::open_archive(archive, None, None).map_err(|err| err.to_string())?;
        Ok(Self {
            path,
            scene: None,
            verified: Some(LoadedScene {
                scene,
                source: SceneSource::Cooked(Box::new(session)),
            }),
        })
    }

    pub fn new(
        path: &'a Path,
        scene: Option<&'a str>,
        publisher: Option<&PublisherProof>,
    ) -> Result<Self, String> {
        let verified = publisher
            .map(|proof| load_cooked(path, scene, Some(proof)))
            .transpose()?;
        Ok(Self {
            path,
            scene,
            verified,
        })
    }

    fn load(self) -> Result<LoadedScene, String> {
        match self.verified {
            Some(loaded) => Ok(loaded),
            None => load_scene(self.path, self.scene),
        }
    }
}

struct PlayingScene {
    runner: ScriptedRunner,
    meshes: MeshCache,
    input: Option<InputMap>,
    threads: usize,
}

/// 仅影响当前启动进程，测量可显式选择串行，不能写进工程或玩家偏好。
pub fn parallel_threads() -> Result<usize, String> {
    let Some(value) = std::env::var_os("XGC_THREADS") else {
        return Ok(1);
    };
    value
        .to_str()
        .and_then(|s| s.parse().ok())
        .filter(|n| (1..=64).contains(n))
        .ok_or_else(|| "XGC_THREADS 须为 1 到 64 的整数".into())
}

impl PlayingScene {
    fn new(
        mut runner: ScriptedRunner,
        meshes: MeshCache,
        input: Option<InputMap>,
        threads: usize,
    ) -> Self {
        runner.set_parallel_threads(threads);
        Self {
            runner,
            meshes,
            input,
            threads,
        }
    }
}

impl LoadedScene {
    fn runner(
        &self,
        trust: NativePluginTrust<'_>,
        uses_input: bool,
        scope: xgc_store::DataScope,
    ) -> Result<PlayingScene, String> {
        let threads = parallel_threads()?;
        let (session, file) = match &self.source {
            SceneSource::Project(session, file) => (session, file),
            SceneSource::Cooked(session) => {
                let world = session.restore_world()?;
                let (runner, meshes, input) =
                    session.runner(world, self.scene.clone(), trust, uses_input, scope)?;
                return Ok(PlayingScene::new(runner, meshes, input, threads));
            }
        };
        let manifest = session.manifest();
        let mut world = if manifest.native_plugins.is_empty() {
            World::new()
        } else {
            session.project_components().create_world()
        };
        session.restore_scene(file, &mut world)?;
        // 有原生代码时，即使无头不采样输入也要先拒绝坏映射，不能先执行 DLL 初始化。
        let input = if uses_input || !manifest.native_plugins.is_empty() {
            project_input_map(session)?
        } else {
            None
        };
        world.set_collision_layers(&manifest.layers);
        let assets = asset_paths(Some(session.root()), &manifest.search_paths)
            .with_shader_root(manifest.content.shaders.as_deref());
        let (mut runner, meshes) = ScriptedRunner::with_assets(world, assets);
        runner.set_user_data(xgc_store::UserData::local(
            scope,
            Some(&manifest.game_id),
            session.root(),
        ));
        runner.load_game_text(input.as_ref())?;
        trust.attach_project(&mut runner, session)?;
        let catalog = manifest.scene_catalog.clone();
        let next_entity_id = manifest.next_entity_id;
        let session = session.clone();
        runner.set_scene_source(catalog, self.scene.clone(), next_entity_id, move |file| {
            session
                .load_scene(&file.world)
                .map_err(|err| err.to_string())
        });
        runner.prepare_streaming()?;
        Ok(PlayingScene::new(runner, meshes, input, threads))
    }
}

enum SceneSource {
    Project(Box<ProjectSession>, String),
    Cooked(Box<CookedSession>),
}

impl SceneSource {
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
        let world = file.world.clone();
        return Ok(LoadedScene {
            scene: identity.to_owned(),
            source: SceneSource::Project(Box::new(project), world),
        });
    }
    load_cooked(path, scene, None)
}

fn load_cooked(
    path: &Path,
    scene: Option<&str>,
    publisher: Option<&PublisherProof>,
) -> Result<LoadedScene, String> {
    let (session, scene) =
        CookedSession::open(path, scene, publisher).map_err(|err| match err {
            CookedOpenError::Verification(_) => format!("cooked 文件校验失败：{err}"),
            _ => err.to_string(),
        })?;
    Ok(LoadedScene {
        scene,
        source: SceneSource::Cooked(Box::new(session)),
    })
}

/// 单独的自动化分区，复验时不得写入测试者的真实设置和存档。
pub fn verify_game(
    launch: Launch<'_>,
    trust: NativePluginTrust<'_>,
) -> Result<PlayerStats, String> {
    let loaded = launch.load()?;
    let PlayingScene { runner, .. } =
        loaded.runner(trust, true, xgc_store::DataScope::Automation)?;
    run_headless_steps(runner, 2, |runner, _| runner.step().map(|_| ()))
}

/// 选择登记场景后以固定 60 Hz 执行指定帧数，支持项目和 cooked 目录。
pub fn run_headless(
    launch: Launch<'_>,
    frames: u64,
    trust: NativePluginTrust<'_>,
) -> Result<PlayerStats, String> {
    let loaded = launch.load()?;
    let PlayingScene { runner, .. } = loaded.runner(trust, false, xgc_store::DataScope::Player)?;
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
