//! 项目清单 `project.xgc`：三个宿主的共同入口。
//!
//! 这里只放**项目级**信息：入口场景、关卡顺序、内容目录、输入映射、画面设置和碰撞矩阵。
//! 单个场景仍是 `scenes/*.json` 的 `WorldData`，两者各自版本化；清单不重复场景内容。
//!
//! 路径一律是项目相对路径（正斜杠），读写边界都走
//! `xgc_base::path::normalize_project_relative`，不在这里另写一套。

use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use xgc_base::layer::CollisionLayers;
use xgc_base::path::normalize_project_relative;
use xgc_base::render_settings::{RenderQuality, RenderSettings};
use xgc_base::scene_catalog::{SceneCatalog, SceneFile};
use xgc_base::EntityId;

use crate::{
    load_world, load_world_with_bytes, replace_world_if_unchanged, write_atomic_checked, Result,
    StoreError,
};
use xgc_world::{ProjectComponents, WorldData};

mod authoring;
pub use authoring::{CreationIssue, ScriptIssue};
#[cfg(windows)]
mod build;
#[cfg(windows)]
pub use build::{ProfileDocument, WindowsProfile};
mod copy;
pub use copy::{containing_release, CopyKind, CopyReview};
mod native_plugins;
#[cfg(windows)]
mod plugin_usage;
#[cfg(windows)]
pub use plugin_usage::NativePluginUsage;
mod output;
pub(crate) use output::is_link;
mod recent;
mod settings;
pub use native_plugins::{
    audit_native_plugin_files, check_native_plugin_grants, NativeGrantReport,
    NativePluginDeclaration, NativePluginGrant, VerifiedNativePlugin,
};
pub use recent::RecentProjects;
pub use settings::ProjectSettings;
mod prefab_apply;
pub(crate) use prefab_apply::save_value_prefab_if_unchanged;
pub use prefab_apply::{has_pending_prefab_apply, PrefabSceneChange};

/// 第 5 版要求稳定的游戏身份。不能按展示名或路径推断缺失的身份。
pub const PROJECT_FORMAT_VERSION: u32 = 5;
const PROJECT_FILE: &str = "project.xgc";
const PROJECT_LOCK: &str = ".xgc-project.lock";
const PROJECT_CONFLICT: &str = "项目清单已被外部修改；请重新打开项目";

impl StoreError {
    /// 让宿主区分清单并发冲突与字段或权限错误，不依赖本地化的显示文本。
    pub fn is_project_conflict(&self) -> bool {
        matches!(self, Self::Format(reason) if reason == PROJECT_CONFLICT)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectManifest {
    pub format_version: u32,
    pub game_id: xgc_base::GameId,
    /// 已承诺的项目 ID 区间的上界，`u64::MAX` 表示耗尽。
    pub next_entity_id: u64,
    pub name: String,
    pub scene_catalog: SceneCatalog,
    pub content: ProjectContent,
    #[serde(default)]
    pub search_paths: Vec<String>,
    /// 输入映射的项目相对路径；没有输入映射时为 None。
    #[serde(default)]
    pub input: Option<String>,
    #[serde(default, skip_serializing_if = "RenderSettings::is_default")]
    pub render: RenderSettings,
    #[serde(default, skip_serializing_if = "RenderQuality::is_default")]
    pub quality: RenderQuality,
    #[serde(default, skip_serializing_if = "CollisionLayers::is_default")]
    pub layers: CollisionLayers,
    /// 只声明磁盘身份与目录，不授予加载或执行原生代码的权限。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub native_plugins: Vec<NativePluginDeclaration>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectContent {
    pub models: String,
    pub textures: String,
    pub audio: String,
    /// 没有着色器目录时为空。
    #[serde(default)]
    pub shaders: Option<String>,
    pub prefabs: String,
    pub scripts: String,
}

impl ProjectManifest {
    /// 读盘后 / 写盘前的唯一校验点。清单不自洽时宁可拒载，也不让宿主
    /// 带着半份路径去猜。
    pub fn validate(&self) -> Result<()> {
        validate_version(self.format_version)?;
        if self.next_entity_id == 0 {
            return Err(StoreError::Format(
                "project.xgc 的 next_entity_id 必须至少为 1".into(),
            ));
        }
        if self.name.trim().is_empty() {
            return Err(StoreError::Format("project.xgc 的 name 不能为空".into()));
        }
        self.scene_catalog
            .validate()
            .map_err(|err| StoreError::Format(format!("project.xgc 的 scene_catalog：{err}")))?;
        self.normalized("content.models", &self.content.models)?;
        self.normalized("content.textures", &self.content.textures)?;
        self.normalized("content.audio", &self.content.audio)?;
        self.normalized("content.prefabs", &self.content.prefabs)?;
        self.normalized("content.scripts", &self.content.scripts)?;
        if let Some(shaders) = &self.content.shaders {
            if !shaders.trim().is_empty() {
                self.normalized("content.shaders", shaders)?;
            }
        }
        for search in &self.search_paths {
            self.normalized("search_paths", search)?;
        }
        if let Some(input) = &self.input {
            self.normalized("input", input)?;
        }
        self.layers
            .validate()
            .map_err(|err| StoreError::Format(format!("project.xgc 的 layers 不合法：{err}")))?;
        native_plugins::validate_declarations(&self.native_plugins)
    }

    /// 尚未接入原生行为的入口可直接拒绝，无需解析描述或读取 DLL。
    pub fn require_no_native_plugins(&self, operation: &str) -> Result<()> {
        if self.native_plugins.is_empty() {
            Ok(())
        } else {
            Err(StoreError::Format(format!(
                "{operation} 暂不支持带 native_plugins 声明的项目"
            )))
        }
    }

    fn normalized(&self, field: &str, raw: &str) -> Result<String> {
        normalize_project_relative(raw).map_err(|defect| {
            StoreError::Format(format!("project.xgc 的 {field} 不合法（{raw}）：{defect}"))
        })
    }
}

pub fn save_project(path: &Path, manifest: &ProjectManifest) -> Result<()> {
    manifest.validate()?;
    let root = project_parent(path);
    fs::create_dir_all(root)?;
    let _lock = lock_recovered_project(root)?;
    match fs::symlink_metadata(path) {
        Ok(_) => {
            let path = checked_manifest_path(path, root)?;
            let bytes = fs::read(&path)?;
            let current = decode_manifest(&bytes)?;
            if manifest.game_id != current.game_id {
                return Err(StoreError::Format(
                    "保存不能更改游戏身份，请另存工程".into(),
                ));
            }
            if manifest.next_entity_id < current.next_entity_id {
                return Err(StoreError::Format("项目 ID 水位不能回退".into()));
            }
            write_manifest(&path, manifest, Some(&bytes))
        }
        Err(err) if err.kind() == ErrorKind::NotFound => write_manifest(path, manifest, None),
        Err(err) => Err(err.into()),
    }
}

pub fn load_project(path: &Path) -> Result<ProjectManifest> {
    decode_manifest(&fs::read(path)?)
}

fn validate_version(format_version: u32) -> Result<()> {
    if format_version == PROJECT_FORMAT_VERSION {
        return Ok(());
    }
    Err(StoreError::Format(format!(
        "project.xgc 版本 {format_version} 不受支持（当前 {PROJECT_FORMAT_VERSION}）"
    )))
}

fn decode_manifest(bytes: &[u8]) -> Result<ProjectManifest> {
    let manifest: ProjectManifest = match ron::de::from_bytes(bytes) {
        Ok(manifest) => manifest,
        Err(err) => {
            // 只在解析失败时区分版本错误与当前清单破损，不尝试载入旧清单。
            #[derive(Deserialize)]
            struct Header {
                format_version: u32,
            }
            if let Ok(header) = ron::de::from_bytes::<Header>(bytes) {
                validate_version(header.format_version)?;
            }
            return Err(StoreError::Format(format!("project.xgc 解析失败：{err}")));
        }
    };
    manifest.validate()?;
    Ok(manifest)
}

fn manifest_text(manifest: &ProjectManifest) -> Result<String> {
    ron::ser::to_string_pretty(manifest, ron::ser::PrettyConfig::default())
        .map_err(|err| StoreError::Format(format!("project.xgc 序列化失败：{err}")))
}

fn write_manifest(path: &Path, manifest: &ProjectManifest, expected: Option<&[u8]>) -> Result<()> {
    let text = manifest_text(manifest)?;
    write_atomic_checked(
        path,
        text.as_bytes(),
        expected.map(|bytes| (bytes, PROJECT_CONFLICT)),
    )
}

fn project_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn checked_manifest_path(path: &Path, root: &Path) -> Result<PathBuf> {
    let canonical = path.canonicalize()?;
    if canonical.parent() != Some(root.canonicalize()?.as_path()) || !canonical.is_file() {
        return Err(StoreError::Format(
            "项目清单必须是项目根目录内的文件".into(),
        ));
    }
    Ok(canonical)
}

fn lock_project(root: &Path) -> Result<File> {
    // 固定锁文件跨越清单的 rename，所有写进程都锁同一文件。关闭句柄释放锁。
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(PROJECT_LOCK))?;
    lock.lock()?;
    Ok(lock)
}

fn lock_recovered_project(root: &Path) -> Result<File> {
    let lock = lock_project(root)?;
    prefab_apply::recover_pending(root)?;
    Ok(lock)
}

/// 已打开的项目：清单 + 根目录。三个宿主都从这里取入口场景与内容根，
/// 不再各自拼 `entry_scene` 的路径。
#[derive(Clone, Debug)]
pub struct ProjectSession {
    root: PathBuf,
    manifest_path: PathBuf,
    manifest: ProjectManifest,
    components: Option<Arc<ProjectComponents>>,
}

impl ProjectSession {
    /// `path` 可以是项目目录，也可以直接是 `project.xgc`。
    pub fn open(path: &Path) -> Result<Self> {
        let manifest_path = if path.is_dir() {
            path.join(PROJECT_FILE)
        } else {
            path.to_path_buf()
        };
        let manifest = load_project(&manifest_path)?;
        Self::from_manifest(&manifest_path, manifest)
    }

    /// 离线工具可先构造候选清单，复用同一项目路径解析和校验。
    pub fn from_manifest(path: &Path, manifest: ProjectManifest) -> Result<Self> {
        manifest.validate()?;
        let root = project_parent(path);
        let manifest_path = checked_manifest_path(path, root)?;
        let (components, _plugin_files) =
            native_plugins::load_components(project_parent(&manifest_path), &manifest)?;
        Ok(Self {
            root: root.to_path_buf(),
            manifest_path,
            manifest,
            components: components.map(Arc::new),
        })
    }

    /// 先持久化水位，再交出尚未使用的连续 ID。撤销或丢弃草稿可以留下空号。
    pub fn reserve_entity_ids(
        &mut self,
        count: usize,
        world_next_id: EntityId,
    ) -> Result<Range<u64>> {
        self.advance_entity_ids(world_next_id, |_, manifest| {
            u64::try_from(count)
                .ok()
                .and_then(|count| manifest.next_entity_id.checked_add(count))
                .ok_or_else(|| StoreError::Format("项目实体 ID 已耗尽".into()))
        })
    }

    /// 只读预览使用当下的项目水位。提交时持锁复核，预览不领号。
    pub fn authoring_entity_id_start(&self, world_next_id: EntityId) -> Result<EntityId> {
        let current = self.checked_authoring_manifest()?;
        self.entity_id_start(&current.manifest, world_next_id)
            .map(EntityId::from_raw)
    }

    /// 提交端保留计划中显式指定的 ID。已绑定的场景须仍登记在原路径。
    pub fn claim_entity_ids(
        &mut self,
        binding: Option<(&str, &Path)>,
        first: EntityId,
        last: EntityId,
        world_next_id: EntityId,
    ) -> Result<()> {
        if first > last || last.validate().is_err() {
            return Err(StoreError::Format("项目实体 ID 范围不合法".into()));
        }
        self.advance_entity_ids(world_next_id, |session, manifest| {
            if let Some((scene, expected_path)) = binding {
                session.current_scene_path(manifest, scene, expected_path)?;
            }
            let start = manifest.next_entity_id;
            if first.raw() < start {
                return Err(StoreError::Format(format!(
                    "实体 ID {first} 低于项目水位 next_entity_id={start}；请重新规划"
                )));
            }
            Ok(last.raw() + 1)
        })?;
        Ok(())
    }

    fn entity_id_start(&self, manifest: &ProjectManifest, world_next_id: EntityId) -> Result<u64> {
        let start = manifest.next_entity_id;
        if start < world_next_id.raw() || start < self.manifest.next_entity_id {
            return Err(StoreError::Format(
                "项目 ID 水位落后于场景或当前会话".into(),
            ));
        }
        Ok(start)
    }

    fn advance_entity_ids(
        &mut self,
        world_next_id: EntityId,
        end: impl FnOnce(&Self, &ProjectManifest) -> Result<u64>,
    ) -> Result<Range<u64>> {
        let (_lock, mut current) = self.lock_current_project()?;
        let start = self.entity_id_start(&current.manifest, world_next_id)?;
        let end = end(self, &current.manifest)?;
        if end != start {
            current.manifest.next_entity_id = end;
            write_manifest(&self.manifest_path, &current.manifest, Some(&current.bytes))?;
        }
        self.manifest.next_entity_id = end;
        Ok(start..end)
    }

    /// 查找已登记场景。文件缺失时仍按登记路径识别，保存入口才能发现冲突。
    pub fn containing_scene(path: &Path) -> Result<Option<(Self, String)>> {
        let requested = std::path::absolute(path)?;
        let target = resolved_location(&requested)?;
        let roots = requested.ancestors().skip(1).chain(
            (target != requested)
                .then_some(target.as_path())
                .into_iter()
                .flat_map(|path| path.ancestors().skip(1)),
        );
        for root in roots {
            let manifest = root.join(PROJECT_FILE);
            match fs::symlink_metadata(&manifest) {
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => return Err(err.into()),
            }
            let session = Self::open(&manifest)?;
            if let Some(file) = session.scene_file_at_locations(&requested, &target)? {
                let scene = file.world.clone();
                return Ok(Some((session, scene)));
            }
        }
        Ok(None)
    }

    /// 以宿主指定的实际文件路径查找本项目中的场景登记。
    pub fn scene_file_at(&self, path: &Path) -> Result<Option<&SceneFile>> {
        let requested = std::path::absolute(path)?;
        let target = resolved_location(&requested)?;
        self.scene_file_at_locations(&requested, &target)
    }

    fn scene_file_at_locations(
        &self,
        requested: &Path,
        target: &Path,
    ) -> Result<Option<&SceneFile>> {
        for file in &self.manifest.scene_catalog.files {
            let declared = self.root.join(&file.world);
            let resolved = resolved_location(&declared)?;
            if same_location(&declared, requested) || same_location(&resolved, target) {
                if !resolved.starts_with(project_parent(&self.manifest_path)) {
                    return Err(StoreError::Format("场景必须位于项目根目录内".into()));
                }
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 打开项目时已校验的清单路径。记录此值可避免回放依赖调用方的路径拼写。
    pub fn manifest_path(&self) -> &Path {
        &self.manifest_path
    }

    /// 与另一个已校验的清单路径比较，复用 Store 的平台路径语义。
    pub fn matches_manifest_path(&self, canonical: &Path) -> bool {
        same_location(&self.manifest_path, canonical)
    }

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    /// 编辑和播放器的选场入口使用登记的物理世界路径。
    pub fn entry_scene(&self) -> &str {
        let catalog = &self.manifest.scene_catalog;
        &catalog
            .find_scene(&catalog.entry_scene)
            .expect("项目入口路径已经校验")
            .expect("项目入口已经登记")
            .world
    }

    /// 文件经规范化和实际路径校验后才交给宿主，确保目录链接不会把输入读到项目之外。
    pub fn input_path(&self) -> Result<Option<PathBuf>> {
        self.manifest
            .input
            .as_deref()
            .map(|input| self.resolve_input_file(input))
            .transpose()
    }

    /// 候选映射使用和 Play 相同的路径边界，未确认前无需改写工程清单。
    pub fn resolve_input_file(&self, input: &str) -> Result<PathBuf> {
        let relative = self.manifest.normalized("input", input)?;
        let root = self.root.canonicalize()?;
        let path = root.join(relative).canonicalize()?;
        if !path.starts_with(&root) || !path.is_file() {
            return Err(StoreError::Format(format!(
                "输入映射 {input} 必须是项目内的文件"
            )));
        }
        Ok(path)
    }

    /// 保留词法路径供作者会话定位被删除或尚未生成的场景。
    pub fn scene_path(&self, scene: &str) -> Result<PathBuf> {
        let world = registered_world(&self.manifest, scene)?
            .ok_or_else(|| StoreError::Format(format!("场景没有登记在 project.xgc 里：{scene}")))?;
        Ok(self.root.join(world))
    }

    /// 实际读写前校验文件位置，目录链接不能将场景引出项目根。
    pub fn canonical_scene_path(&self, scene: &str) -> Result<PathBuf> {
        self.canonical_scene_file(&self.scene_path(scene)?)
    }

    /// 删除文件或解除登记后，对原路径的请求仍属于原作者会话。
    pub fn matches_scene_location(
        &self,
        scene: &str,
        expected_path: &Path,
        requested: &Path,
    ) -> Result<bool> {
        let requested = std::path::absolute(requested)?;
        let declared = std::path::absolute(self.scene_path(scene)?)?;
        Ok(same_location(&declared, &requested)
            || same_location(expected_path, &resolved_location(&requested)?))
    }

    fn current_scene_path(
        &self,
        manifest: &ProjectManifest,
        scene: &str,
        expected_path: &Path,
    ) -> Result<PathBuf> {
        let path = self.canonical_registered_scene(manifest, scene)?;
        if !same_location(&path, expected_path) {
            return Err(StoreError::Format("场景路径已变；请重新打开项目".into()));
        }
        Ok(path)
    }

    fn canonical_registered_scene(
        &self,
        manifest: &ProjectManifest,
        scene: &str,
    ) -> Result<PathBuf> {
        let world = registered_world(manifest, scene)?
            .ok_or_else(|| StoreError::Format("场景登记已变；请重新打开项目".into()))?;
        self.canonical_scene_file(&self.root.join(world))
    }

    fn canonical_scene_file(&self, path: &Path) -> Result<PathBuf> {
        let root = project_parent(&self.manifest_path);
        let path = path.canonicalize()?;
        if !path.starts_with(root) || !path.is_file() {
            return Err(StoreError::Format("场景必须是项目根目录内的文件".into()));
        }
        Ok(path)
    }

    /// 已登记场景的作者保存和 ID 分配串行使用同一把项目锁。
    pub fn save_scene_if_unchanged(
        &self,
        scene: &str,
        expected_path: &Path,
        data: &WorldData,
        expected: &[u8],
    ) -> Result<Vec<u8>> {
        let (_lock, current) = self.lock_current_project()?;
        let canonical = self.current_scene_path(&current.manifest, scene, expected_path)?;
        check_reserved_ids(data, &current.manifest, "场景")?;
        replace_world_if_unchanged(&canonical, data, expected)
    }

    /// 正常读取不创建锁。若读取跨过预制体事务，不能采纳可能已经回滚的中间态。
    pub fn load_scene_for_authoring(&self, scene: &str) -> Result<(PathBuf, WorldData, Vec<u8>)> {
        self.recover_prefab_apply()?;
        let current = self.checked_authoring_manifest()?;
        let path = self.canonical_registered_scene(&current.manifest, scene)?;
        let (data, bytes) = load_world_with_bytes(&path)?;
        let root = project_parent(&self.manifest_path);
        if root.join(PROJECT_LOCK).try_exists()?
            && (has_pending_prefab_apply(root)?
                || fs::read(&path)? != bytes
                || has_pending_prefab_apply(root)?)
        {
            return Err(StoreError::Format("场景读取期间项目已变化，请重试".into()));
        }
        Ok((path, data, bytes))
    }

    /// 先审查登记路径。读取、解码和建列共用同一个文件句柄。
    pub fn restore_scene(
        &self,
        scene: &str,
        world: &mut xgc_world::World,
    ) -> std::result::Result<(), String> {
        let path = self
            .canonical_scene_path(scene)
            .map_err(|err| format!("读取场景 {scene} 失败：{err}"))?;
        let file = File::open(path).map_err(|err| format!("读取场景 {scene} 失败：{err}"))?;
        crate::world_rows::restore_file(world, file).map_err(|err| format!("恢复世界失败：{err}"))
    }

    pub fn load_scene(&self, scene: &str) -> Result<WorldData> {
        load_world(&self.canonical_scene_path(scene)?)
    }

    pub fn load_entry(&self) -> Result<WorldData> {
        self.load_scene(self.entry_scene())
    }
}

fn registered_world<'a>(manifest: &'a ProjectManifest, scene: &str) -> Result<Option<&'a str>> {
    let world = normalize_project_relative(scene)
        .map_err(|defect| StoreError::Format(format!("场景路径不合法（{scene}）：{defect}")))?;
    Ok(manifest
        .scene_catalog
        .find_world(&world)
        .map(|file| file.world.as_str()))
}

fn check_reserved_ids(data: &WorldData, manifest: &ProjectManifest, kind: &str) -> Result<()> {
    if data.next_id > manifest.next_entity_id
        || data
            .entities
            .iter()
            .any(|entity| entity.id.raw() >= manifest.next_entity_id)
    {
        return Err(StoreError::Format(format!(
            "{kind}使用了尚未预留的实体 ID（next_entity_id={}）",
            manifest.next_entity_id
        )));
    }
    Ok(())
}

/// 即使已打开的快照被移除，原路径也不能退化为新建目标。
pub fn matches_snapshot_location(canonical: &Path, requested: &Path) -> Result<bool> {
    Ok(same_location(
        canonical,
        &resolved_location(&std::path::absolute(requested)?)?,
    ))
}

fn resolved_location(path: &Path) -> Result<PathBuf> {
    match path.canonicalize() {
        Ok(path) => Ok(path),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return Err(err.into());
            };
            // 不把断开的链接当成可直接创建的新文件。
            match fs::symlink_metadata(path) {
                Err(missing) if missing.kind() == ErrorKind::NotFound => {
                    Ok(resolved_location(parent)?.join(name))
                }
                _ => Err(err.into()),
            }
        }
        Err(err) => Err(err.into()),
    }
}

fn same_location(first: &Path, second: &Path) -> bool {
    if cfg!(windows) {
        first.to_string_lossy().to_lowercase() == second.to_string_lossy().to_lowercase()
    } else {
        first == second
    }
}
