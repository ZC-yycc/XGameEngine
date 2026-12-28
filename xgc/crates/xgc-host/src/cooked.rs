//! 由签名清单定位并读取游戏包中的世界。窗口、命令行和切关使用同一路径。

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use xgc_asset::{publisher::PublisherProof, AssetPaths, CookContent, CookManifest, CookRuntime};
use xgc_base::scene_catalog::SceneFile;
use xgc_render::MeshCache;
use xgc_sim::InputMap;
use xgc_store::{audit_native_plugin_files, VerifiedNativePlugin};
use xgc_world::{ProjectComponents, World, WorldData};

use crate::{native::NativePluginTrust, ScriptedRunner};

#[derive(Debug)]
pub enum CookedOpenError {
    Verification(Vec<String>),
    MissingManifest,
    AssetsOnly,
    Scene(String),
}

impl fmt::Display for CookedOpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Verification(differences) => write!(f, "{}", differences.join("；")),
            Self::Scene(message) => f.write_str(message),
            Self::MissingManifest => f.write_str("缺少 cooked 游戏包清单 cook.json"),
            Self::AssetsOnly => f.write_str("cooked 资产目录没有入口场景"),
        }
    }
}

impl std::error::Error for CookedOpenError {}

pub struct CookedSession {
    assets: AssetPaths,
    manifest: Arc<CookManifest>,
    native: Option<CookedPlugins>,
    entry_path: String,
    entry_bytes: Vec<u8>,
}

struct CookedPlugins {
    components: ProjectComponents,
    files: Vec<VerifiedNativePlugin>,
}

impl CookedPlugins {
    fn audit(root: &Path, manifest: &CookManifest) -> Result<Option<Self>, String> {
        let declared = manifest.content.native_plugins();
        if declared.is_empty() {
            return Ok(None);
        }
        let (components, mut files) = audit_native_plugin_files(root, declared)
            .map_err(|err| format!("校验 cooked 原生插件失败：{err}"))?;
        for (plugin, file) in declared.iter().zip(&mut files) {
            // 用 Store 实际打开的原文核对包文件表。两个检查之间不能换掉 DLL 或描述。
            manifest.check_file_bytes(&plugin.metadata, file.metadata_bytes())?;
            let library = file
                .read_library()
                .map_err(|err| format!("{}：{err}", plugin.library))?;
            manifest.check_file_bytes(&plugin.library, &library)?;
        }
        Ok(Some(Self { components, files }))
    }
}

impl CookedSession {
    /// 启动场景的原文只打开一次。选关错误延后到整包核验之后，保留 CLI 的错误优先级。
    pub fn open(
        root: &Path,
        requested: Option<&str>,
        publisher: Option<&PublisherProof>,
    ) -> Result<(Self, String), CookedOpenError> {
        let mut selected = Err(CookedOpenError::AssetsOnly);
        let (manifest, assets, selected_bytes) =
            xgc_asset::verify_manifest_with_file(root, publisher, |manifest| {
                let CookContent::Playable { scene_catalog, .. } = &manifest.content else {
                    return None;
                };
                match scene_catalog.select(requested) {
                    Ok((file, identity)) => {
                        selected = Ok((file.world.clone(), identity.to_owned()));
                        Some(&file.world)
                    }
                    Err(error) => {
                        selected = Err(CookedOpenError::Scene(error));
                        None
                    }
                }
            })
            .map_err(CookedOpenError::Verification)?
            .ok_or(CookedOpenError::MissingManifest)?
            .into_runtime();
        let native = CookedPlugins::audit(root, &manifest)
            .map_err(|err| CookedOpenError::Verification(vec![err]))?;
        let (path, scene) = selected?;
        let bytes = selected_bytes.ok_or_else(|| {
            CookedOpenError::Verification(vec![format!("manifest 未登记文件：{path}")])
        })?;
        let session = Self {
            assets,
            manifest,
            native,
            entry_path: path,
            entry_bytes: bytes,
        };
        Ok((session, scene))
    }

    pub fn root(&self) -> &Path {
        self.assets.root()
    }

    pub fn runtime(&self) -> &CookRuntime {
        &self.manifest.runtime
    }

    pub fn input_map(&self) -> Result<Option<InputMap>, String> {
        let Some(path) = &self.runtime().input else {
            return Ok(None);
        };
        let bytes = self.manifest.read_verified_file(self.root(), path)?;
        let text = std::str::from_utf8(&bytes).map_err(|err| format!("输入映射 {path}：{err}"))?;
        InputMap::parse_ron(text)
            .map(Some)
            .map_err(|err| format!("输入映射 {path}：{err}"))
    }

    /// 只有调用方要求交回完整文档时才保留所有实体。
    pub fn entry_data(&self) -> Result<WorldData, String> {
        decode_scene(&self.entry_path, &self.entry_bytes)
    }

    pub fn restore_world(&self) -> Result<World, String> {
        let mut world = self
            .native
            .as_ref()
            .map_or_else(World::new, |native| native.components.create_world());
        xgc_store::restore_world_binary(&mut world, &self.entry_bytes)
            .map_err(|err| format!("读取 cooked 世界 {} 失败：{err}", self.entry_path))?;
        Ok(world)
    }

    pub fn runner(
        &self,
        mut world: World,
        scene: String,
        trust: NativePluginTrust<'_>,
        uses_input: bool,
        scope: xgc_store::DataScope,
    ) -> Result<(ScriptedRunner, MeshCache, Option<InputMap>), String> {
        // 无头不采样输入，但原生库初始化之前也必须先拒绝坏输入映射。
        let input = if uses_input || self.native.is_some() {
            self.input_map()?
        } else {
            None
        };
        world.set_collision_layers(&self.runtime().layers);
        let (mut runner, meshes) = ScriptedRunner::with_assets(world, self.assets.clone());
        runner.set_user_data(xgc_store::UserData::local(
            scope,
            self.runtime().game_id.as_ref(),
            self.root(),
        ));
        let CookContent::Playable {
            next_entity_id,
            scene_catalog,
            native_plugins,
        } = &self.manifest.content
        else {
            unreachable!("资产目录不能建立游戏包会话");
        };
        let files = self
            .native
            .as_ref()
            .map_or(&[][..], |native| native.files.as_slice());
        trust.attach_cooked(&mut runner, native_plugins, files)?;
        let manifest = Arc::clone(&self.manifest);
        let root = self.root().to_owned();
        runner.set_scene_source(scene_catalog.clone(), scene, *next_entity_id, move |file| {
            load_scene(&root, &manifest, file)
        });
        Ok((runner, meshes, input))
    }
}

fn load_scene(root: &Path, manifest: &CookManifest, file: &SceneFile) -> Result<WorldData, String> {
    // 读取时核对本次字节，校验后被改写的世界也不能进入固定步。
    let bytes = manifest.read_verified_file(root, &file.world)?;
    decode_scene(&file.world, &bytes)
}

fn decode_scene(path: &str, bytes: &[u8]) -> Result<WorldData, String> {
    xgc_store::decode_world(bytes).map_err(|err| format!("读取 cooked 世界 {path} 失败：{err}"))
}
