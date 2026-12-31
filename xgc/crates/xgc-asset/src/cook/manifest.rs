//! 游戏包的登记、签名和文件验证。包清单的版本独立于世界编码。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use xgc_base::layer::CollisionLayers;
use xgc_base::path::normalize_project_relative;
use xgc_base::plugin_metadata::NativePluginDeclaration;
use xgc_base::render_settings::{RenderQuality, RenderSettings};
use xgc_base::scene_catalog::SceneCatalog;

use crate::{is_link, is_meta_path, AssetCatalog, AssetPaths};

use super::game::Payload;
use super::publish::{conflict, directory_exists, marker_exists, metadata, MARKER};
use super::publisher::PublisherProof;

// 文件与清单都要用同一版摘要。旧包只允许从源码项目重建到新目录。
const COOK_VERSION: u32 = 5;
pub(super) const MANIFEST: &str = "cook.json";
const WORLD_DIR: &str = "Worlds";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CookedFile {
    pub path: String,
    pub size: u64,
    pub hash: String,
}

impl CookedFile {
    pub(super) fn from_bytes(path: &str, bytes: &[u8]) -> Self {
        Self {
            path: path.to_owned(),
            size: bytes.len() as u64,
            hash: crate::content_digest(bytes),
        }
    }

    // 增量复用与运行时读盘都必须核对原文，只比大小会漏掉等长替换。
    pub(super) fn matches_bytes(&self, bytes: &[u8]) -> bool {
        bytes.len() as u64 == self.size && crate::content_digest(bytes) == self.hash
    }

    pub(super) fn read_verified(&self, dir: &Path) -> Result<Vec<u8>, String> {
        let bytes = read_package_file(dir, &self.path)?;
        self.check_bytes(&bytes)?;
        Ok(bytes)
    }

    pub(super) fn check_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        if !self.matches_bytes(bytes) {
            return Err(format!("文件内容变化：{}", self.path));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CookRuntime {
    /// 无项目的独立世界显式写 null，项目包沿用工程身份。该字段纳入包摘要。
    #[serde(deserialize_with = "Option::deserialize")]
    pub game_id: Option<xgc_base::GameId>,
    pub search_paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shaders: Option<String>,
    pub input: Option<String>,
    #[serde(default, skip_serializing_if = "RenderSettings::is_default")]
    pub render: RenderSettings,
    #[serde(default, skip_serializing_if = "RenderQuality::is_default")]
    pub quality: RenderQuality,
    #[serde(default, skip_serializing_if = "CollisionLayers::is_default")]
    pub layers: CollisionLayers,
}

impl CookRuntime {
    /// 单世界没有项目清单，沿用根目录内的可选输入映射。
    pub fn standalone(root: &Path) -> Self {
        Self {
            input: root.join("input.ron").is_file().then(|| "input.ron".into()),
            ..Self::default()
        }
    }

    pub(super) fn normalized(mut self) -> Result<Self, String> {
        let normalize = |field: &str, path: &str| {
            normalize_project_relative(path)
                .map_err(|err| format!("cook.json 的 {field} 路径 {path} 不合法：{err}"))
        };
        for path in &mut self.search_paths {
            *path = normalize("search_paths", path)?;
        }
        if let Some(path) = &mut self.shaders {
            *path = normalize("shaders", path)?;
        }
        if let Some(path) = &mut self.input {
            *path = normalize("input", path)?;
            validate_asset_path(path)?;
        }
        self.render = self.render.sanitized();
        self.quality = self.quality.sanitized();
        self.layers
            .validate()
            .map_err(|err| format!("cook.json 的 layers 不合法：{err}"))?;
        Ok(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CookContent {
    // 空结构变体也执行未知字段检查。
    Assets {},
    Playable {
        next_entity_id: u64,
        scene_catalog: SceneCatalog,
        /// 缺省为空，无插件包的文件表与完整性摘要保持原样。
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        native_plugins: Vec<NativePluginDeclaration>,
    },
}

impl CookContent {
    pub(super) fn validate(&self) -> Result<(), String> {
        let Self::Playable {
            next_entity_id,
            scene_catalog,
            native_plugins,
        } = self
        else {
            return Ok(());
        };
        if *next_entity_id == 0 {
            return Err("cook.json 的 next_entity_id 必须至少为 1".into());
        }
        scene_catalog
            .validate()
            .map_err(|err| format!("cook.json 的 scene_catalog：{err}"))?;
        for file in &scene_catalog.files {
            let directory = file.world.split_once('/').map(|(directory, _)| directory);
            if directory != Some(WORLD_DIR) || !has_world_extension(&file.world) {
                return Err(format!(
                    "包内场景 {} 必须登记到 {WORLD_DIR}/ 下的 .xgcb 文件：{}",
                    file.scene, file.world
                ));
            }
        }
        let plugin_paths = native_plugins
            .iter()
            .flat_map(NativePluginDeclaration::paths);
        for path in plugin_paths.clone() {
            validate_asset_path(path)?;
        }
        validate_paths(
            scene_catalog
                .files
                .iter()
                .map(|file| file.world.as_str())
                .chain(plugin_paths),
        )
    }

    pub fn native_plugins(&self) -> &[NativePluginDeclaration] {
        match self {
            Self::Assets {} => &[],
            Self::Playable { native_plugins, .. } => native_plugins,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CookManifest {
    pub version: u32,
    pub content: CookContent,
    pub files: Vec<CookedFile>,
    pub runtime: CookRuntime,
    pub signature: String,
}

impl CookManifest {
    pub(super) fn new(content: CookContent, runtime: CookRuntime, capacity: usize) -> Self {
        Self {
            version: COOK_VERSION,
            content,
            runtime,
            files: Vec::with_capacity(capacity),
            signature: String::new(),
        }
    }

    /// 打开已登记文件，返回通过大小和摘要校验的同一份字节。
    pub fn read_verified_file(&self, dir: &Path, relative: &str) -> Result<Vec<u8>, String> {
        let file = self
            .file(relative)
            .ok_or_else(|| format!("manifest 未登记文件：{relative}"))?;
        file.read_verified(dir)
    }

    /// 校验调用方已打开并锁定的原文，避免验包与原生装载采用不同的文件实例。
    pub fn check_file_bytes(&self, relative: &str, bytes: &[u8]) -> Result<(), String> {
        self.file(relative)
            .ok_or_else(|| format!("manifest 未登记文件：{relative}"))?
            .check_bytes(bytes)
    }

    pub(crate) fn file(&self, relative: &str) -> Option<&CookedFile> {
        self.files
            .binary_search_by(|file| file.path.as_str().cmp(relative))
            .ok()
            .map(|index| &self.files[index])
    }

    fn validate_entries(&self) -> Result<(), String> {
        self.content.validate()?;
        let mut worlds = match &self.content {
            CookContent::Assets {} => BTreeSet::new(),
            CookContent::Playable { scene_catalog, .. } => scene_catalog
                .files
                .iter()
                .map(|file| file.world.as_str())
                .collect(),
        };
        if self
            .files
            .windows(2)
            .any(|pair| pair[0].path >= pair[1].path)
        {
            return Err("manifest 文件表必须按路径排序且不重复".into());
        }
        validate_paths(self.files.iter().map(|file| file.path.as_str()))?;
        for file in &self.files {
            // 增量载荷以摘要作文件名。摘要即使来自重新计算过外层校验的清单，也不能带路径。
            if file.hash.len() != 64
                || !file
                    .hash
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            {
                return Err(format!("manifest 文件摘要不合法：{}", file.path));
            }
            if !worlds.remove(file.path.as_str()) {
                validate_asset_path(&file.path)?;
            }
        }
        if let Some(missing) = worlds.first() {
            return Err(format!("manifest 未登记场景文件：{missing}"));
        }
        if let Some(input) = &self.runtime.input {
            if self.file(input).is_none() {
                return Err(format!("manifest 未登记项目输入映射：{input}"));
            }
        }
        for path in self
            .content
            .native_plugins()
            .iter()
            .flat_map(NativePluginDeclaration::paths)
        {
            if self.file(path).is_none() {
                return Err(format!("manifest 未登记原生插件文件：{path}"));
            }
        }
        Ok(())
    }
}

/// 只映射物理文件路径。脚本所见的场景键和关卡顺序由同一场景目录保留。
pub fn cooked_world_path(source_world: &str) -> Result<String, String> {
    let source = normalize_project_relative(source_world)
        .map_err(|err| format!("源世界路径 {source_world} 不合法：{err}"))?;
    let path = Path::new(&source).with_extension("xgcb");
    let relative = path.to_str().expect("源世界路径为 UTF-8");
    Ok(format!("{WORLD_DIR}/{}", relative.replace('\\', "/")))
}

fn has_world_extension(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xgcb"))
}

pub(super) fn validate_asset_path(path: &str) -> Result<(), String> {
    let top = path.split('/').next().unwrap_or_default();
    if [MANIFEST, MARKER, WORLD_DIR, "world.json", "world.xgcb"]
        .iter()
        .any(|name| top.eq_ignore_ascii_case(name))
        || has_world_extension(path)
    {
        return Err(format!("资产路径占用 cooked 保留名称：{path}"));
    }
    Ok(())
}

pub(super) fn validate_paths<'a>(paths: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    let mut files = BTreeSet::new();
    let mut directories = BTreeMap::new();
    for path in paths {
        if normalize_project_relative(path).as_deref() != Ok(path) {
            return Err(format!("manifest 文件路径不合法：{path}"));
        }
        if !files.insert(path.to_lowercase()) {
            return Err(format!("manifest 文件路径冲突：{path}"));
        }
        let mut parent = path;
        while let Some((directory, _)) = parent.rsplit_once('/') {
            let registered = directories
                .entry(directory.to_lowercase())
                .or_insert(directory);
            if *registered != directory {
                return Err(format!(
                    "manifest 目录路径冲突：{registered} 与 {directory}"
                ));
            }
            parent = directory;
        }
    }
    if let Some((_, dir)) = directories.iter().find(|(key, _)| files.contains(*key)) {
        return Err(format!("manifest 路径同时是文件和目录：{dir}"));
    }
    Ok(())
}

pub(super) fn file_entry(out: &Path, relative: &str) -> Result<CookedFile, String> {
    let bytes = read_package_file(out, relative)?;
    Ok(CookedFile::from_bytes(relative, &bytes))
}

pub(super) fn seal(manifest: &mut CookManifest) -> Result<(), String> {
    manifest.files.sort_by(|a, b| a.path.cmp(&b.path));
    manifest.validate_entries()?;
    manifest.signature = signature(manifest);
    Ok(())
}

pub(super) fn write_manifest(out: &Path, manifest: &CookManifest) -> Result<(), String> {
    let text = serde_json::to_string_pretty(manifest)
        .map_err(|err| format!("manifest 序列化失败：{err}"))?;
    fs::write(out.join(MANIFEST), text).map_err(|err| format!("写入 manifest 失败：{err}"))
}

/// 显式世界工具可以使用无清单的资产根；可运行包入口要求 `Some(Playable)`。
pub fn verify_manifest(out: &Path) -> Result<Option<CookManifest>, Vec<String>> {
    Ok(verify_manifest_with_file(out, None, |_| None)?.map(|package| package.manifest))
}

/// 整包校验成功后的清单，以及选中项在同一轮校验中的原文。
#[derive(Debug)]
pub struct VerifiedPackage {
    pub manifest: CookManifest,
    pub selected_bytes: Option<Vec<u8>>,
    root: PathBuf,
    catalog: AssetCatalog,
    payload: Option<Arc<Payload>>,
}

impl VerifiedPackage {
    /// 所有后续读取都绑定同一次验包的根、清单和 GUID 目录。
    /// 启动世界的原文只交给调用者，不让预取线程长期持有。
    pub fn into_runtime(self) -> (Arc<CookManifest>, AssetPaths, Option<Vec<u8>>) {
        let manifest = Arc::new(self.manifest);
        let assets =
            AssetPaths::from_package(self.root, Arc::clone(&manifest), self.catalog, self.payload);
        (manifest, assets, self.selected_bytes)
    }
}

/// 验包时可指定要立即消费的文件。只交付本次逐项核验过的字节，其他文件仍逐个检查、释放。
/// 启动完成后不缓存文件，下次读取仍须按清单校验新打开的内容。
pub fn verify_manifest_with_file(
    out: &Path,
    publisher: Option<&PublisherProof>,
    select: impl FnOnce(&CookManifest) -> Option<&str>,
) -> Result<Option<VerifiedPackage>, Vec<String>> {
    let Some(manifest) = read_manifest(out).map_err(|err| vec![err])? else {
        if publisher.is_some() {
            return Err(vec!["缺少发布者签名对应的 cook.json 清单".into()]);
        }
        return Ok(None);
    };
    // 先重算清单摘要，再验证调用者指定的发布者。选关、资产和插件只消费这份清单。
    if let Some(proof) = publisher {
        proof.verify(&manifest).map_err(|err| vec![err])?;
    }
    check_package_entries(out, &manifest).map_err(|err| vec![err])?;
    verify_contents(out, manifest, None, select).map(Some)
}

pub(super) fn verify_contents(
    out: &Path,
    manifest: CookManifest,
    payload: Option<Arc<Payload>>,
    select: impl FnOnce(&CookManifest) -> Option<&str>,
) -> Result<VerifiedPackage, Vec<String>> {
    let mut catalog = AssetCatalog::default();
    let selected_bytes = verify_files_selecting(
        out,
        &manifest,
        select(&manifest),
        Some(&mut catalog),
        payload.as_deref(),
    )?;
    Ok(VerifiedPackage {
        payload,
        manifest,
        selected_bytes,
        root: out.to_path_buf(),
        catalog,
    })
}

pub(super) fn read_manifest(out: &Path) -> Result<Option<CookManifest>, String> {
    if !directory_exists(out)? {
        return Ok(None);
    }
    read_manifest_file(&out.join(MANIFEST))
}

pub(super) fn read_manifest_file(path: &Path) -> Result<Option<CookManifest>, String> {
    let Some(meta) = metadata(path)? else {
        return Ok(None);
    };
    if !meta.is_file() || is_link(&meta) {
        return Err(conflict(path));
    }
    let text = fs::read_to_string(path).map_err(|err| format!("读取 cook.json 失败：{err}"))?;
    parse_manifest(&text).map(Some)
}

fn parse_manifest(text: &str) -> Result<CookManifest, String> {
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }

    // 先给旧格式版本诊断，再按当前的严格正文解析，避免把旧包当成缺字段的新包。
    let Header { version } =
        serde_json::from_str(text).map_err(|err| format!("cook.json 解析失败：{err}"))?;
    validate_version(version)?;
    let manifest: CookManifest =
        serde_json::from_str(text).map_err(|err| format!("cook.json 解析失败：{err}"))?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

fn validate_version(version: u32) -> Result<(), String> {
    if version != COOK_VERSION {
        return Err(format!(
            "cook.json 版本 {version} 不受支持，当前版本为 {COOK_VERSION}，请重新打包到新目录"
        ));
    }
    Ok(())
}

pub(super) fn validate_manifest(manifest: &CookManifest) -> Result<(), String> {
    validate_version(manifest.version)?;
    if manifest.signature != signature(manifest) {
        return Err("manifest 签名不匹配".into());
    }
    if manifest.runtime.clone().normalized()? != manifest.runtime {
        return Err("cook.json 的运行配置路径未规范化".into());
    }
    manifest.validate_entries()
}

fn signature(manifest: &CookManifest) -> String {
    let data = serde_json::to_vec(&(
        manifest.version,
        &manifest.content,
        &manifest.runtime,
        &manifest.files,
    ))
    .expect("清单的所有字段都可序列化");
    crate::content_digest(&data)
}

pub(super) fn verify_files(out: &Path, manifest: &CookManifest) -> Result<(), Vec<String>> {
    verify_files_selecting(out, manifest, None, None, None).map(drop)
}

fn verify_files_selecting(
    out: &Path,
    manifest: &CookManifest,
    selected: Option<&str>,
    mut catalog: Option<&mut AssetCatalog>,
    payload: Option<&Payload>,
) -> Result<Option<Vec<u8>>, Vec<String>> {
    let mut differences = Vec::new();
    let mut retained = None;
    for (i, file) in manifest.files.iter().enumerate() {
        let result = match payload {
            Some(data) => data.read(i, file),
            None => file.read_verified(out),
        };
        match result {
            Ok(bytes) => {
                // 直接消费同一次校验的原文。验包后重扫磁盘会使改名的 .meta 改写既有引用。
                if let Some(catalog) = catalog
                    .as_deref_mut()
                    .filter(|_| is_meta_path(Path::new(&file.path)))
                {
                    let path = out.join(&file.path);
                    match std::str::from_utf8(&bytes) {
                        Ok(text) => catalog.register(&path, text),
                        Err(err) => catalog
                            .issues
                            .push(format!("{}：读取失败 {err}", path.display())),
                    }
                }
                if Some(file.path.as_str()) == selected {
                    retained = Some(bytes);
                }
            }
            Err(error) => differences.push(error),
        }
    }
    if differences.is_empty() {
        Ok(retained)
    } else {
        Err(differences)
    }
}

pub(super) fn read_package_file(out: &Path, relative: &str) -> Result<Vec<u8>, String> {
    let path = checked_file(out, relative)?;
    fs::read(&path).map_err(|err| format!("读取 {relative} 失败：{err}"))
}

pub(crate) fn checked_file(out: &Path, relative: &str) -> Result<std::path::PathBuf, String> {
    if normalize_project_relative(relative).as_deref() != Ok(relative) {
        return Err(format!("manifest 文件路径不合法：{relative}"));
    }
    if !directory_exists(out)? {
        return Err(format!("缺少文件：{relative}"));
    }
    let mut path = out.to_path_buf();
    if let Some((parents, _)) = relative.rsplit_once('/') {
        for parent in parents.split('/') {
            path.push(parent);
            if !directory_exists(&path)? {
                return Err(format!("缺少文件：{relative}"));
            }
        }
    }
    let path = out.join(relative);
    let Some(meta) = metadata(&path)? else {
        return Err(format!("缺少文件：{relative}"));
    };
    if !meta.is_file() || is_link(&meta) {
        return Err(conflict(&path));
    }
    Ok(path)
}

/// 同一份文件表约束验证与目录回收，避免包根的额外文件参与 GUID 和路径查找。
pub(super) fn check_package_entries(out: &Path, manifest: &CookManifest) -> Result<(), String> {
    check_entries(
        out,
        MANIFEST,
        manifest.files.iter().map(|file| file.path.as_str()),
        true,
    )
}

pub(super) fn check_entries<'a>(
    out: &Path,
    header: &'a str,
    paths: impl Iterator<Item = &'a str>,
    allow_marker: bool,
) -> Result<(), String> {
    let mut files = BTreeSet::from([Path::new(header)]);
    let mut directories = BTreeSet::new();
    for relative in paths {
        let path = Path::new(relative);
        files.insert(path);
        directories.extend(
            path.ancestors()
                .skip(1)
                .filter(|p| !p.as_os_str().is_empty()),
        );
    }
    let mut pending = vec![out.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let entries = fs::read_dir(&directory)
            .map_err(|err| format!("读取 {} 失败：{err}", directory.display()))?;
        for entry in entries {
            let entry = entry.map_err(|err| format!("读取 {} 失败：{err}", directory.display()))?;
            let path = entry.path();
            let relative = path.strip_prefix(out).expect("扫描路径来自输出目录");
            let meta = fs::symlink_metadata(&path)
                .map_err(|err| format!("读取 {} 失败：{err}", path.display()))?;
            if is_link(&meta) {
                return Err(conflict(&path));
            }
            if allow_marker && relative == Path::new(MARKER) && marker_exists(out)? {
                continue;
            }
            if meta.is_dir() && directories.contains(relative) {
                pending.push(path);
            } else if !meta.is_file() || !files.contains(relative) {
                return Err(conflict(&path));
            }
        }
    }
    Ok(())
}
