//! 项目文件引用的读取入口，供运行时、体检和打包共用查找顺序。

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use xgc_base::path::{normalize_project_relative, PathDefect};

use crate::{cook::external_path, AssetCatalog, CookManifest};

/// 实际读到的字节和等待包文件锁的时间，包含随后取消或未通过校验的读取。
#[derive(Default)]
pub struct ReadAccounting {
    pub bytes: u64,
    pub lock_wait_ns: u64,
}

/// 清单声明的读取兜底根。宿主启动时准备一次，按来源探测项目磁盘或包内登记表。
#[derive(Clone, Debug, Default)]
pub struct SearchPaths {
    directories: Vec<String>,
}

impl SearchPaths {
    /// 按声明顺序规范化目录，跳过非法项。合法目录可以在查找时才出现。
    pub fn new(paths: &[String]) -> Self {
        Self {
            directories: paths
                .iter()
                .filter_map(|path| normalize_project_relative(path).ok())
                .collect(),
        }
    }
}

/// 宿主加载模型与脚本时共享一个 GUID 目录，解析本身仍走同一入口。
#[derive(Clone, Debug, Default)]
pub struct AssetPaths {
    root: PathBuf,
    search: SearchPaths,
    pub(crate) catalog: Option<Arc<AssetCatalog>>,
    pub(crate) manifest: Option<Arc<CookManifest>>,
    pub(crate) shader_root: Option<String>,
    payload: Option<Arc<crate::game::Payload>>,
}

impl AssetPaths {
    pub fn new(
        root: impl Into<PathBuf>,
        search: SearchPaths,
        catalog: Option<AssetCatalog>,
    ) -> Self {
        Self {
            root: root.into(),
            search,
            catalog: catalog.map(Arc::new),
            shader_root: None,
            manifest: None,
            payload: None,
        }
    }

    pub fn with_shader_root(mut self, root: Option<&str>) -> Self {
        self.shader_root = root.filter(|s| !s.trim().is_empty()).map(str::to_owned);
        self
    }

    pub(crate) fn from_package(
        root: PathBuf,
        manifest: Arc<CookManifest>,
        catalog: AssetCatalog,
        payload: Option<Arc<crate::game::Payload>>,
    ) -> Self {
        Self {
            root,
            search: SearchPaths::new(&manifest.runtime.search_paths),
            shader_root: manifest.runtime.shaders.clone(),
            catalog: Some(Arc::new(catalog)),
            manifest: Some(manifest),
            payload,
        }
    }

    pub fn resolve(&self, reference: &str) -> Result<PathBuf, ReadPathError> {
        self.find(reference, &self.search)
    }

    pub fn resolve_direct(&self, reference: &str) -> Result<PathBuf, ReadPathError> {
        self.find(reference, &SearchPaths::default())
    }

    fn find(&self, reference: &str, search: &SearchPaths) -> Result<PathBuf, ReadPathError> {
        // 包内只探测登记表。后来新增的同名直达文件不能抢先命中，丢失的登记项
        // 也不能被另一个搜索目录悄悄顶替，实际打开时由验包入口报错。
        resolve_with(
            &self.root,
            reference,
            search,
            self.catalog.as_deref(),
            |path| match &self.manifest {
                Some(manifest) => self
                    .relative(path)
                    .is_ok_and(|name| manifest.file(&name).is_some()),
                None => path.is_file(),
            },
        )
    }

    pub(crate) fn relative(&self, path: &Path) -> Result<String, String> {
        path.strip_prefix(&self.root)
            .ok()
            .and_then(Path::to_str)
            .map(|name| name.replace('\\', "/"))
            .ok_or_else(|| format!("不是包内路径：{}", path.display()))
    }

    pub fn package_catalog(&self) -> Option<&Arc<AssetCatalog>> {
        self.manifest.as_ref().and(self.catalog.as_ref())
    }

    pub fn is_archive(&self) -> bool {
        self.payload.is_some()
    }

    /// 包内路径只是定位键，禁止对单文件资源包拼接磁盘路径后读取。
    fn read_package(&self, manifest: &CookManifest, relative: &str) -> Result<Vec<u8>, String> {
        match &self.payload {
            Some(data) => data.read_path(manifest, relative),
            None => manifest.read_verified_file(&self.root, relative),
        }
    }

    /// 流送和读档只查登记路径。先限长，再按块检查取消。包内始终核对清单原文。
    pub fn read_bounded(
        &self,
        relative: &str,
        limit: u64,
        accounting: &mut ReadAccounting,
        mut check: impl FnMut() -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        check()?;
        let entry = if let Some(manifest) = &self.manifest {
            let index = manifest
                .files
                .binary_search_by(|f| f.path.as_str().cmp(relative))
                .map_err(|_| format!("manifest 未登记文件：{relative}"))?;
            let file = &manifest.files[index];
            if file.size > limit {
                return Err(format!("文件超过读取预算：{relative}"));
            }
            if let Some(payload) = &self.payload {
                return payload.read_checked(index, file, accounting, &mut check);
            }
            Some(file)
        } else {
            None
        };
        let path = crate::cook::checked_file(&self.root, relative)?;
        let mut file = std::fs::File::open(path).map_err(|e| format!("{relative}：{e}"))?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        if size > limit || entry.is_some_and(|f| f.size != size) {
            return Err(format!("文件长度超过预算或与清单不符：{relative}"));
        }
        let bytes = read_exact_chunks(&mut file, size, accounting, &mut check)?;
        if std::io::Read::read(&mut file, &mut [0]).map_err(|e| e.to_string())? != 0 {
            return Err(format!("读取中文件增长：{relative}"));
        }
        if let Some(manifest) = &self.manifest {
            manifest.check_file_bytes(relative, &bytes)?;
        }
        Ok(bytes)
    }

    /// 验包时只确认了当时的原文，不能替代本次读取。
    pub fn read_file(&self, path: &Path) -> Result<Vec<u8>, String> {
        if let Some(manifest) = &self.manifest {
            self.read_package(manifest, &self.relative(path)?)
        } else {
            std::fs::read(path).map_err(|err| err.to_string())
        }
    }

    /// 外链相对于模型所在目录，不走搜索路径。包内与组包阶段共用同一套 URI 折叠规则。
    pub fn read_model_dependency(&self, model: &Path, uri: &str) -> Result<Vec<u8>, String> {
        if let Some(manifest) = &self.manifest {
            let model = self.relative(model)?;
            let relative = external_path(&model, uri)
                .ok_or_else(|| format!("{model}：外链不是项目内的文件路径 {uri}"))?;
            self.read_package(manifest, &relative)
        } else {
            let base = model.parent().unwrap_or_else(|| Path::new("."));
            self.read_file(&base.join(uri.strip_prefix("file://").unwrap_or(uri)))
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

pub(crate) fn read_exact_chunks(
    reader: &mut impl std::io::Read,
    size: u64,
    accounting: &mut ReadAccounting,
    check: &mut dyn FnMut() -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    let len = usize::try_from(size).map_err(|_| "读取长度溢出")?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).map_err(|e| e.to_string())?;
    let mut buf = [0; 32768];
    while bytes.len() < len {
        check()?;
        let n = (len - bytes.len()).min(buf.len());
        let n = match reader.read(&mut buf[..n]) {
            Ok(0) => return Err("文件读取不完整".into()),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("文件读取不完整：{e}")),
        };
        accounting.bytes += n as u64;
        bytes.extend_from_slice(&buf[..n]);
    }
    Ok(bytes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadPathError {
    Invalid(PathDefect),
    Missing {
        relative: String,
        /// 项目相对候选，首项为直达路径，其余按清单顺序排列。
        tried: Vec<String>,
    },
    GuidRequiresCatalog,
    UnknownGuid(String),
    MissingGuidFile {
        reference: String,
        path: PathBuf,
    },
}

impl fmt::Display for ReadPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(defect) => write!(f, "{defect}"),
            Self::Missing { relative, tried } => {
                write!(f, "文件不存在：{relative}")?;
                if tried.len() > 1 {
                    write!(f, "（已按 search_paths 试过：{}）", tried.join(", "))?;
                }
                Ok(())
            }
            Self::GuidRequiresCatalog => write!(f, "guid:// 需要资产目录"),
            Self::UnknownGuid(reference) => write!(f, "资产目录没有 {reference}"),
            Self::MissingGuidFile { reference, path } => {
                write!(f, "{reference} 对应的文件不存在：{}", path.display())
            }
        }
    }
}

impl std::error::Error for ReadPathError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Invalid(defect) => Some(defect),
            _ => None,
        }
    }
}

/// 查找项目中的文件。普通引用先规范化，再探测直达路径和有序的兜底根。
///
/// `catalog` 可借用宿主对同一项目的扫描结果。`guid://` 直接用目录登记的路径，
/// 因为登记的是文件的物理位置。返回值已含项目根，保留根的相对或绝对形式，
/// 调用方可直接读盘或用 `strip_prefix(root)` 取得打包用的相对路径。
/// 路径规则为词法校验，文件探测沿用 `Path::is_file` 的链接语义。
pub fn resolve_read_path(
    root: &Path,
    reference: &str,
    search_paths: &SearchPaths,
    catalog: Option<&AssetCatalog>,
) -> Result<PathBuf, ReadPathError> {
    resolve_with(root, reference, search_paths, catalog, Path::is_file)
}

fn resolve_with(
    root: &Path,
    reference: &str,
    search_paths: &SearchPaths,
    catalog: Option<&AssetCatalog>,
    exists: impl Fn(&Path) -> bool,
) -> Result<PathBuf, ReadPathError> {
    if reference.starts_with("guid://") {
        let catalog = catalog.ok_or(ReadPathError::GuidRequiresCatalog)?;
        let path = catalog
            .resolve(reference)
            .ok_or_else(|| ReadPathError::UnknownGuid(reference.to_string()))?;
        return if exists(path) {
            Ok(path.to_path_buf())
        } else {
            Err(ReadPathError::MissingGuidFile {
                reference: reference.to_string(),
                path: path.to_path_buf(),
            })
        };
    }

    let relative = normalize_project_relative(reference).map_err(ReadPathError::Invalid)?;
    let mut path = root.join(&relative);
    if exists(&path) {
        return Ok(path);
    }
    for directory in &search_paths.directories {
        path.clear();
        path.push(root);
        path.push(directory);
        path.push(&relative);
        if exists(&path) {
            return Ok(path);
        }
    }

    // 命中时无需分配诊断候选，缺失时才恢复按尝试顺序排列的相对路径。
    let tried = std::iter::once(relative.clone())
        .chain(
            search_paths
                .directories
                .iter()
                .map(|directory| format!("{directory}/{relative}")),
        )
        .collect();
    Err(ReadPathError::Missing { relative, tried })
}
