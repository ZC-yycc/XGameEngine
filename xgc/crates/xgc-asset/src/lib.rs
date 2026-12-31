//! 资产目录：扫描项目里的 `.meta`，把 `guid://…` 映射到实际文件路径。
//!
//! 只读、确定性：按路径排序遍历，重复 GUID 记录 issue 并保留第一条；不生成 /
//! 改写 `.meta`。

#![deny(unsafe_code)]

mod cook;
pub mod localization;
mod material;
mod material_maps;
pub use material::{MaterialAsset, SurfaceBinding};
pub use material_maps::{
    MapCatalog, MapImage, MapSlot, MaterialMaps, MAP_SLOTS, MAP_TABLE_BINDING, MAP_TABLE_SIZE,
};
mod read_path;

pub use cook::{
    apply_delta, cook_project, cook_project_filtered, cook_project_with_prefab_dependencies,
    cook_project_with_runtime, cooked_world_path, external_path, game, gltf_external_paths,
    pack_project, publisher, recover_package, script_asset_references, verify_manifest,
    verify_manifest_with_file, CookContent, CookManifest, CookRuntime, CookedFile, PackTarget,
    PrefabDependencies, VerifiedPackage,
};
pub use read_path::{resolve_read_path, AssetPaths, ReadAccounting, ReadPathError, SearchPaths};

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use xgc_base::path::parse_guid_reference;

/// 与发布清单共用 BLAKE3 内容摘要。只用于版本比较，不能代替原生插件授权。
/// 让库按 CPU 选择向量化实现，避免重读大模型时逐字节串行累乘。
pub fn content_digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

#[derive(Debug)]
pub enum AssetError {
    Io(String),
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "资产目录读取失败：{message}"),
        }
    }
}

impl std::error::Error for AssetError {}

#[derive(Clone, Debug, Default)]
pub struct AssetCatalog {
    by_guid: BTreeMap<String, PathBuf>,
    duplicate_guids: BTreeSet<String>,
    issues: Vec<String>,
}

impl AssetCatalog {
    fn register(&mut self, meta_path: &Path, text: &str) {
        let meta: MetaFile = match ron::from_str(text) {
            Ok(meta) => meta,
            Err(err) => {
                self.issues
                    .push(format!("{}：解析失败 {err}", meta_path.display()));
                return;
            }
        };
        let asset_path = meta_path.with_extension("");
        if let Some(existing) = self.by_guid.get(&meta.guid) {
            self.duplicate_guids.insert(meta.guid.clone());
            self.issues.push(format!(
                "GUID {} 重复：{} 与 {}",
                meta.guid,
                existing.display(),
                asset_path.display()
            ));
            return;
        }
        self.by_guid.insert(meta.guid, asset_path);
    }

    pub fn len(&self) -> usize {
        self.by_guid.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_guid.is_empty()
    }

    pub fn issues(&self) -> &[String] {
        &self.issues
    }

    /// `guid://<hex>` 或裸 `<hex>`；只返回已登记资产。
    pub fn resolve(&self, reference: &str) -> Option<&Path> {
        let guid = reference.strip_prefix("guid://").unwrap_or(reference);
        self.by_guid.get(guid).map(PathBuf::as_path)
    }

    /// 继承链依赖唯一身份，遇到重复登记时不能按文件顺序选基资产。
    pub fn resolve_unique(&self, reference: &str) -> Result<&Path, String> {
        let guid = parse_guid_reference(reference)
            .ok_or_else(|| format!("无效的 guid:// 引用：{reference}"))?;
        if self.duplicate_guids.contains(guid) {
            return Err(format!("GUID {guid} 重复，无法唯一解析"));
        }
        self.by_guid
            .get(guid)
            .map(PathBuf::as_path)
            .ok_or_else(|| format!("找不到资产 {reference}"))
    }

    /// 变体从文件路径进入解析时，也必须能用同一 GUID 反查到该文件。
    pub fn unique_reference_for_path(&self, path: &Path) -> Result<String, String> {
        let guid = self
            .guid_for_path(path)
            .ok_or_else(|| format!("预制体变体 {} 没有可用的 GUID", path.display()))?;
        let reference = format!("guid://{guid}");
        self.resolve_unique(&reference)?;
        Ok(reference)
    }

    /// 按扫描时的路径查找对应资产身份，供从文件浏览器选中的路径使用。
    pub fn guid_for_path(&self, path: &Path) -> Option<&str> {
        self.by_guid
            .iter()
            .find_map(|(guid, asset)| (asset == path).then_some(guid.as_str()))
    }

    pub fn contains(&self, guid: &str) -> bool {
        let guid = guid.strip_prefix("guid://").unwrap_or(guid);
        self.by_guid.contains_key(guid)
    }
}

pub fn scan(root: &Path) -> Result<AssetCatalog, AssetError> {
    let metas = find_files(root, is_meta_path)
        .map_err(|err| AssetError::Io(format!("{}：{err}", root.display())))?;
    Ok(catalog_from_metas(metas.iter().map(PathBuf::as_path)))
}

pub fn is_meta_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "meta")
}

fn catalog_from_metas<'a>(metas: impl IntoIterator<Item = &'a Path>) -> AssetCatalog {
    let mut catalog = AssetCatalog::default();
    for meta_path in metas {
        let text = match std::fs::read_to_string(meta_path) {
            Ok(text) => text,
            Err(err) => {
                catalog
                    .issues
                    .push(format!("{}：读取失败 {err}", meta_path.display()));
                continue;
            }
        };
        catalog.register(meta_path, &text);
    }
    catalog
}

#[derive(Debug, Deserialize)]
struct MetaFile {
    guid: String,
}

/// 按路径排序枚举普通资产文件。链接可能越出项目或形成环，扫描不跟随。
pub fn find_files(dir: &Path, matches: impl Fn(&Path) -> bool) -> std::io::Result<Vec<PathBuf>> {
    find_files_in(dir, |_| true, matches)
}

fn find_files_in(
    dir: &Path,
    descend: impl Fn(&Path) -> bool,
    matches: impl Fn(&Path) -> bool,
) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut directories = vec![dir.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if !(kind.is_dir() && descend(&path) || kind.is_file() && matches(&path)) {
                continue;
            }
            // 先排除构建目录，再检查属性。并行发布可能在枚举后移走这些目录。
            #[cfg(windows)]
            if is_link(&entry.metadata()?) {
                continue;
            }
            if kind.is_dir() {
                directories.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // 目录 junction 不一定会被 is_symlink 识别。
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.is_symlink()
}
