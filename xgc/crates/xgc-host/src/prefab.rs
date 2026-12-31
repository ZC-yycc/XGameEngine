//! 编辑宿主共用的预制体来源解析与写回事务。

mod apply;
mod preview;
mod projection;
mod variant;
pub use apply::{ApplyResult, PrefabApply, SharedInstance};
pub use preview::{instance_overrides, PrefabChange};

use std::path::{Path, PathBuf};

use std::sync::Arc;
use xgc_asset::{AssetCatalog, AssetPaths};
use xgc_base::path::{normalize_project_relative, parse_guid_reference};
use xgc_store::{is_prefab_path, resolve_prefab, ResolvedPrefab, StoreError};
use xgc_world::{Registry, WorldData};

/// 实例持久化的来源决定读取哪个资产，变体一律从自身 GUID 开始解析。
pub fn load_instance_prefab(
    root: Option<&Path>,
    source: &str,
    registry: &Registry,
) -> Result<(PathBuf, WorldData), String> {
    let Some(root) = root else {
        let path = canonical_prefab_path(Path::new(source))?;
        let data = load_standalone(&path, registry)?;
        return Ok((path, data));
    };
    let project = ProjectPrefabs::new(root)?;
    project.load_instance(source, registry)
}

pub fn load_standalone(path: &Path, registry: &Registry) -> Result<WorldData, String> {
    let path = canonical_prefab_path(path)?;
    Ok(standalone_catalog(&path)?.load(&path, registry)?.world)
}

// 独立场景以绝对路径保存外层来源。无项目清单时，GUID 只允许指向资产所在目录树。
fn standalone_catalog(path: &Path) -> Result<ProjectPrefabs, String> {
    let root = path
        .ancestors()
        .skip(1)
        .find(|dir| dir.join("project.xgc").is_file())
        .or_else(|| path.parent())
        .ok_or("预制体没有父目录")?;
    ProjectPrefabs::new(root)
}

fn path_text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("预制体路径无法编码为 UTF-8：{}", path.display()))
}

fn project_relative(path: &Path) -> Result<String, String> {
    let text = path_text(path)?;
    normalize_project_relative(text).map_err(|err| format!("预制体项目相对路径不合法：{err}"))
}

pub fn canonical_prefab_path(path: &Path) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|err| format!("找不到预制体 {}：{err}", path.display()))?;
    if !is_prefab_path(&path) {
        return Err(format!(
            "预制体路径须以 .prefab.json 结尾：{}",
            path.display()
        ));
    }
    Ok(path)
}

pub struct ProjectPrefabs {
    root: PathBuf,
    catalog: Arc<AssetCatalog>,
    package: Option<AssetPaths>,
}

impl ProjectPrefabs {
    pub fn new(root: &Path) -> Result<Self, String> {
        let root = root
            .join(".")
            .canonicalize()
            .map_err(|err| format!("读取项目根目录失败：{err}"))?;
        let catalog = xgc_asset::scan(&root).map_err(|err| err.to_string())?;
        Ok(Self {
            root,
            catalog: Arc::new(catalog),
            package: None,
        })
    }

    pub(crate) fn from_assets(assets: &AssetPaths) -> Result<Self, String> {
        match assets.package_catalog() {
            Some(catalog) => Ok(Self {
                root: assets.root().into(),
                catalog: Arc::clone(catalog),
                package: Some(assets.clone()),
            }),
            None => Self::new(assets.root()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 一次预制体检查中的字段引用和来源文件必须使用相同的 GUID 目录。
    pub fn catalog(&self) -> &AssetCatalog {
        &self.catalog
    }

    pub fn path(&self, input: &Path) -> Result<PathBuf, String> {
        if let Some(assets) = &self.package {
            let relative = project_relative(input.strip_prefix(&self.root).unwrap_or(input))?;
            let path = assets
                .resolve_direct(&relative)
                .map_err(|e| e.to_string())?;
            if !is_prefab_path(&path) {
                return Err(format!("预制体路径须以 .prefab.json 结尾：{relative}"));
            }
            return Ok(path);
        }
        let path = if input.is_absolute() {
            canonical_prefab_path(input)?
        } else {
            canonical_prefab_path(&self.root.join(project_relative(input)?))?
        };
        if !path.starts_with(&self.root) {
            return Err(format!("预制体必须位于项目内：{}", path.display()));
        }
        Ok(path)
    }

    pub fn base_path(&self, guid: &str) -> Result<PathBuf, String> {
        self.path(self.catalog.resolve_unique(guid)?)
    }

    pub fn source_path(&self, source: &str) -> Result<PathBuf, String> {
        if parse_guid_reference(source).is_some() {
            return self.base_path(source);
        }
        if source.starts_with("guid://") {
            let path = self
                .catalog
                .resolve(source)
                .ok_or_else(|| format!("找不到预制体来源 {source}"))?;
            return self.path(path);
        }
        self.path(&self.root.join(project_relative(Path::new(source))?))
    }

    /// 同一批实例共用项目目录，仍逐一核对来源和变体的实际身份。
    pub fn load_instance(
        &self,
        source: &str,
        registry: &Registry,
    ) -> Result<(PathBuf, WorldData), String> {
        let path = self.source_path(source)?;
        let prefab = self.load(&path, registry)?;
        if prefab
            .variant_source
            .as_deref()
            .is_some_and(|guid| guid != source)
        {
            return Err("预制体变体必须使用其自身的 GUID 作为实例来源".into());
        }
        Ok((path, prefab.world))
    }

    pub fn load(&self, path: &Path, registry: &Registry) -> Result<ResolvedPrefab, String> {
        self.resolve(path, registry, |path| match &self.package {
            Some(assets) => assets.read_file(path).map_err(StoreError::Format),
            None => std::fs::read(path).map_err(StoreError::Io),
        })
        .map_err(|err| format!("读取预制体 {} 失败：{err}", path.display()))
    }

    /// 实例化时固定实际使用的资产及其持久来源。变体保留自身 GUID。
    pub fn load_for_instantiation(
        &self,
        path: &Path,
        registry: &Registry,
    ) -> Result<(WorldData, String), String> {
        let prefab = self.load(path, registry)?;
        let source = match prefab.variant_source {
            Some(source) => source,
            None => self.flat_source(path)?,
        };
        Ok((prefab.world, source))
    }

    pub fn resolve(
        &self,
        path: &Path,
        registry: &Registry,
        read: impl FnMut(&Path) -> Result<Vec<u8>, StoreError>,
    ) -> Result<ResolvedPrefab, StoreError> {
        let base = |guid: &str| self.catalog.resolve_unique(guid).map(Path::to_path_buf);
        let identify = |path: &Path| self.catalog.unique_reference_for_path(path);
        if self.package.is_some() {
            xgc_store::resolve_prefab_graph(
                path,
                registry,
                |p| self.path(p).map_err(StoreError::Format),
                base,
                identify,
                read,
            )
        } else {
            resolve_prefab(&self.root, path, registry, base, identify, read)
        }
    }

    fn flat_source(&self, path: &Path) -> Result<String, String> {
        let relative_path = path
            .strip_prefix(&self.root)
            .map_err(|_| format!("预制体必须位于项目内：{}", path.display()))?;
        let relative = project_relative(relative_path)?;
        if self.root.join(&relative) != path {
            return Err(format!("预制体路径无法规范化：{relative_path:?}"));
        }
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(".meta");
        let present = match &self.package {
            Some(assets) => assets.resolve_direct(&format!("{relative}.meta")).is_ok(),
            None => Path::new(&sidecar)
                .try_exists()
                .map_err(|err| format!("读取预制体元数据失败：{err}"))?,
        };
        if !present {
            return Ok(relative);
        }
        let guid = self
            .catalog
            .guid_for_path(path)
            .ok_or_else(|| format!("预制体元数据没有可用的 GUID：{relative}"))?;
        let reference = format!("guid://{guid}");
        // 普通资产继续使用工程原有的短 GUID；完整 GUID 不能有重复登记。
        if parse_guid_reference(&reference).is_some() {
            self.catalog.resolve_unique(&reference)?;
        }
        Ok(reference)
    }
}
