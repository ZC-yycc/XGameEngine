//! 由签名清单定位并读取游戏包中的世界。窗口、命令行和切关使用同一路径。

use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use xgc_asset::{CookContent, CookManifest, CookRuntime};
use xgc_base::scene_catalog::SceneFile;
use xgc_render::MeshCache;
use xgc_sim::InputMap;
use xgc_world::{World, WorldData};

use crate::{asset_paths, ScriptedRunner};

#[derive(Debug)]
pub enum CookedOpenError {
    Verification(Vec<String>),
    MissingManifest,
    AssetsOnly,
}

impl fmt::Display for CookedOpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Verification(differences) => write!(f, "{}", differences.join("；")),
            Self::MissingManifest => f.write_str("缺少 cooked 游戏包清单 cook.json"),
            Self::AssetsOnly => f.write_str("cooked 资产目录没有入口场景"),
        }
    }
}

impl std::error::Error for CookedOpenError {}

#[derive(Clone)]
pub struct CookedSession {
    root: PathBuf,
    manifest: Rc<CookManifest>,
}

impl CookedSession {
    pub fn open(root: &Path) -> Result<Self, CookedOpenError> {
        let manifest = xgc_asset::verify_manifest(root)
            .map_err(CookedOpenError::Verification)?
            .ok_or(CookedOpenError::MissingManifest)?;
        if matches!(manifest.content, CookContent::Assets {}) {
            return Err(CookedOpenError::AssetsOnly);
        }
        Ok(Self {
            root: root.to_path_buf(),
            manifest: Rc::new(manifest),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn runtime(&self) -> &CookRuntime {
        &self.manifest.runtime
    }

    pub fn input_map(&self) -> Result<Option<InputMap>, String> {
        let Some(path) = &self.runtime().input else {
            return Ok(None);
        };
        let bytes = self.manifest.read_verified_file(&self.root, path)?;
        let text = std::str::from_utf8(&bytes).map_err(|err| format!("输入映射 {path}：{err}"))?;
        InputMap::parse_ron(text)
            .map(Some)
            .map_err(|err| format!("输入映射 {path}：{err}"))
    }

    pub fn load_start(&self, requested: Option<&str>) -> Result<(WorldData, String), String> {
        let CookContent::Playable { scene_catalog, .. } = &self.manifest.content else {
            unreachable!("资产目录不能建立游戏包会话");
        };
        let (file, identity) = scene_catalog.select(requested)?;
        Ok((self.load_scene(file)?, identity.to_owned()))
    }

    pub fn runner(&self, mut world: World, scene: String) -> (ScriptedRunner, MeshCache) {
        world.set_collision_layers(&self.runtime().layers);
        let assets = asset_paths(Some(&self.root), &self.runtime().search_paths);
        let (mut runner, meshes) = ScriptedRunner::with_assets(world, assets);
        let CookContent::Playable {
            next_entity_id,
            scene_catalog,
        } = &self.manifest.content
        else {
            unreachable!("资产目录不能建立游戏包会话");
        };
        let session = self.clone();
        runner.set_scene_source(scene_catalog.clone(), scene, *next_entity_id, move |file| {
            session.load_scene(file)
        });
        (runner, meshes)
    }

    fn load_scene(&self, file: &SceneFile) -> Result<WorldData, String> {
        // 读取时核对本次字节，校验后被改写的世界也不能进入固定步。
        let bytes = self.manifest.read_verified_file(&self.root, &file.world)?;
        xgc_store::decode_world(&bytes)
            .map_err(|err| format!("读取 cooked 世界 {} 失败：{err}", file.world))
    }
}
