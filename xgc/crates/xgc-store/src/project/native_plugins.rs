//! 插件目录只消费已验证的字节。校验不是授权，也不需要 OS 装载原生库。

#[cfg(windows)]
mod registration;

use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::OnceLock;

use xgc_base::path::normalize_project_relative;
pub use xgc_base::plugin_metadata::NativePluginDeclaration;
use xgc_world::ProjectComponents;

use super::{
    checked_manifest_path, decode_manifest, lock_project, prefab_apply, project_parent,
    ProjectManifest, ProjectSession, PROJECT_FILE, PROJECT_LOCK,
};
use crate::{Result, StoreError};

/// 调用方显式提交的单组授权。文本格式为 `DLL_SHA256:METADATA_SHA256`，
/// 两个摘要各为 64 位小写十六进制，不接受额外字符。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NativePluginGrant {
    library_sha256: [u8; 32],
    metadata_sha256: [u8; 32],
}

impl FromStr for NativePluginGrant {
    type Err = StoreError;

    fn from_str(text: &str) -> Result<Self> {
        let malformed = || {
            StoreError::Format(
                "原生插件授权必须为 DLL_SHA256:METADATA_SHA256（各 64 位小写十六进制）".into(),
            )
        };
        let (library, metadata) = text.split_once(':').ok_or_else(malformed)?;
        Ok(Self {
            library_sha256: decode_sha256(library).ok_or_else(malformed)?,
            metadata_sha256: decode_sha256(metadata).ok_or_else(malformed)?,
        })
    }
}

/// 通过文件校验的交接对象，不会装载 DLL。宿主应持有整批对象直到装载返回，
/// 否则两个只读共享句柄随对象析构，便不能继续保护校验过的文件字节。
pub struct VerifiedNativePlugin {
    metadata: OpenedPluginFile,
    metadata_bytes: Vec<u8>,
    library: OpenedPluginFile,
    library_sha256: [u8; 32],
}

impl VerifiedNativePlugin {
    /// 来自已校验 DLL 句柄的最终路径，不是清单中的拼接路径。
    pub fn library_path(&self) -> &Path {
        &self.library.path
    }

    pub fn library_sha256(&self) -> [u8; 32] {
        self.library_sha256
    }

    pub fn library_file(&self) -> &File {
        &self.library.file
    }

    /// ABI 握手校验原始字节，不能用重新序列化的描述替代。
    pub fn metadata_bytes(&self) -> &[u8] {
        &self.metadata_bytes
    }

    /// 打包复制已核验的同一份 DLL，不按清单路径再次打开源文件。
    pub fn read_library(&mut self) -> Result<Vec<u8>> {
        use std::io::{Read, Seek};

        let file = &mut self.library.file;
        file.rewind()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn into_file_locks(self) -> [File; 2] {
        [self.metadata.file, self.library.file]
    }
}

impl fmt::Debug for VerifiedNativePlugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedNativePlugin")
            .field("library_path", &self.library_path())
            .finish_non_exhaustive()
    }
}

struct OpenedPluginFile {
    file: File,
    path: PathBuf,
    #[cfg(windows)]
    identity: xgc_base::FileIdentity,
}

#[derive(Clone, Copy)]
struct PluginFile<'a> {
    field: &'static str,
    path: &'a str,
    sha256: &'a str,
}

fn declared_files(declaration: &NativePluginDeclaration) -> [PluginFile<'_>; 2] {
    [
        PluginFile {
            field: "metadata",
            path: &declaration.metadata,
            sha256: &declaration.metadata_sha256,
        },
        PluginFile {
            field: "library",
            path: &declaration.library,
            sha256: &declaration.library_sha256,
        },
    ]
}

impl PluginFile<'_> {
    fn normalized(self) -> Result<String> {
        normalize_project_relative(self.path)
            .map_err(|defect| self.invalid("", &defect.to_string()))
    }

    fn digest(self) -> Result<[u8; 32]> {
        decode_sha256(self.sha256)
            .ok_or_else(|| self.invalid("_sha256", "SHA-256 必须是 64 位小写十六进制"))
    }

    fn invalid(self, suffix: &str, reason: &str) -> StoreError {
        StoreError::Format(format!(
            "native_plugins.{}{suffix}（{}）：{reason}",
            self.field, self.path
        ))
    }
}

fn decode_sha256(text: &str) -> Option<[u8; 32]> {
    fn nibble(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        }
    }
    let bytes = text.as_bytes();
    let mut digest = [0; 32];
    if bytes.len() != digest.len() * 2 {
        return None;
    }
    for (byte, &[hi, lo]) in digest.iter_mut().zip(bytes.as_chunks::<2>().0) {
        *byte = (nibble(hi)? << 4) | nibble(lo)?;
    }
    Some(digest)
}

/// 校验和编辑器诊断共用同一轮逐对消费。只公开声明序号和问题数量，不返回任何许可。
#[derive(Debug, Default)]
pub struct NativeGrantReport {
    pub missing: Vec<usize>,
    pub extra: usize,
    pub duplicate: bool,
}

impl NativeGrantReport {
    pub fn inspect(
        declarations: &[NativePluginDeclaration],
        grants: &[NativePluginGrant],
    ) -> Result<Self> {
        let mut report = Self::default();
        let mut remaining = BTreeSet::new();
        for &grant in grants {
            if !remaining.insert(grant) {
                report.duplicate = true;
            }
        }
        for (index, declaration) in declarations.iter().enumerate() {
            let [metadata, library] = declared_files(declaration);
            if !remaining.remove(&NativePluginGrant {
                library_sha256: library.digest()?,
                metadata_sha256: metadata.digest()?,
            }) {
                report.missing.push(index);
            }
        }
        report.extra = remaining.len();
        Ok(report)
    }
}

/// 项目和包使用同一摘要对集合。文件通过体检不能替代显式许可。
pub fn check_native_plugin_grants(
    declarations: &[NativePluginDeclaration],
    grants: &[NativePluginGrant],
) -> Result<()> {
    let report = NativeGrantReport::inspect(declarations, grants)?;
    if report.duplicate {
        return Err(StoreError::Format("native_plugins 授权重复".into()));
    }
    let missing = report
        .missing
        .iter()
        .map(|&i| declarations[i].library.as_str())
        .collect::<Vec<_>>();
    let mut problems = Vec::new();
    if !missing.is_empty() {
        problems.push(format!("缺少授权（{}）", missing.join("、")));
    }
    if report.extra > 0 {
        problems.push(format!("多余授权（{} 项摘要对不对应声明）", report.extra));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(StoreError::Format(format!(
            "native_plugins：{}",
            problems.join("，")
        )))
    }
}

pub(super) fn validate_declarations(declarations: &[NativePluginDeclaration]) -> Result<()> {
    let mut paths = BTreeSet::new();
    for artifact in declarations.iter().flat_map(declared_files) {
        let path = artifact.normalized()?;
        let first = path.split('/').next().unwrap_or_default();
        if [PROJECT_FILE, PROJECT_LOCK, prefab_apply::PENDING_FILE]
            .iter()
            .any(|reserved| {
                first == *reserved || (cfg!(windows) && first.eq_ignore_ascii_case(reserved))
            })
        {
            return Err(artifact.invalid("", "不能占用项目清单、锁或恢复日志路径"));
        }
        let key = if cfg!(windows) {
            path.to_lowercase()
        } else {
            path
        };
        if !paths.insert(key) {
            return Err(artifact.invalid("", "路径重复或指向同一文件"));
        }
        artifact.digest()?;
    }
    Ok(())
}

pub(super) fn load_components(
    root: &Path,
    manifest: &ProjectManifest,
) -> Result<(Option<ProjectComponents>, Vec<[File; 2]>)> {
    if manifest.native_plugins.is_empty() {
        return Ok((None, Vec::new()));
    }
    let (components, files) = audit_native_plugin_files(root, &manifest.native_plugins)?;
    Ok((
        Some(components),
        files
            .into_iter()
            .map(VerifiedNativePlugin::into_file_locks)
            .collect(),
    ))
}

/// 从已声明的目录读出同一套组件定义及校验过的句柄。整包与原生项目共用，
/// 不需要先写清单，也不会装载原生代码。
pub fn audit_native_plugin_files(
    root: &Path,
    declarations: &[NativePluginDeclaration],
) -> Result<(ProjectComponents, Vec<VerifiedNativePlugin>)> {
    validate_declarations(declarations)?;
    let root = root.canonicalize()?;
    let mut descriptions = Vec::with_capacity(declarations.len());
    let files = verify_files(&root, declarations, |path, plugin| {
        let description = xgc_base::plugin_metadata::parse_plugin_metadata(plugin.metadata_bytes())
            .map_err(|err| {
                StoreError::Format(format!("native_plugins.metadata（{path}）：{err}"))
            })?;
        descriptions.push(description);
        Ok(plugin)
    })?;
    let components = ProjectComponents::from_plugin_metadata(&descriptions)
        .map_err(|err| StoreError::Format(format!("native_plugins：{err}")))?;
    Ok((components, files))
}

pub(super) struct CheckedProject {
    pub(super) manifest: ProjectManifest,
    pub(super) bytes: Vec<u8>,
    // 写边界保留同一批只读句柄，避免在检查与提交之间修改插件文件。
    _plugin_files: Vec<[File; 2]>,
}

impl ProjectSession {
    /// 要求调用方的授权与已打开会话的声明恰好匹配，再复核磁盘声明和文件。
    /// 返回值按清单顺序，且只读不装载，因此项目声明本身不能启用原生行为。
    pub fn verified_native_plugins(
        &self,
        grants: &[NativePluginGrant],
    ) -> Result<Vec<VerifiedNativePlugin>> {
        check_native_plugin_grants(&self.manifest.native_plugins, grants)?;
        self.native_plugin_files()
    }

    /// 组包只复核声明和原始字节，不需要也不能获得运行授权。
    pub fn native_plugin_files(&self) -> Result<Vec<VerifiedNativePlugin>> {
        let (path, manifest, _) =
            read_current_manifest(&self.manifest_path, Some(&self.manifest.native_plugins))?;
        verify_files(
            project_parent(&path),
            &manifest.native_plugins,
            |_, plugin| Ok(plugin),
        )
    }

    pub fn project_components(&self) -> &ProjectComponents {
        static BUILTINS: OnceLock<ProjectComponents> = OnceLock::new();
        self.components.as_deref().unwrap_or_else(|| {
            BUILTINS.get_or_init(|| {
                ProjectComponents::from_plugin_metadata([]).expect("内建组件已通过校验")
            })
        })
    }

    /// 供外部写入口在提交边界复核，不创建锁或文件。帧循环只读已打开的目录。
    pub fn ensure_native_plugins_unchanged(&self) -> Result<()> {
        self.checked_authoring_manifest().map(drop)
    }

    pub(super) fn lock_current_project(&self) -> Result<(File, CheckedProject)> {
        let root = project_parent(&self.manifest_path);
        let lock = lock_project(root)?;
        let current = self.checked_authoring_manifest()?;
        prefab_apply::recover_pending(root)?;
        Ok((lock, current))
    }

    pub(super) fn checked_authoring_manifest(&self) -> Result<CheckedProject> {
        read_current_project(&self.manifest_path, Some(&self.manifest.native_plugins))
    }
}

pub(super) fn read_current_project(
    path: &Path,
    expected: Option<&[NativePluginDeclaration]>,
) -> Result<CheckedProject> {
    let (path, manifest, bytes) = read_current_manifest(path, expected)?;
    let root = project_parent(&path);
    let plugin_files = if expected.is_some() {
        // 相同声明还要再次核对原始字节。不重建已经打开的组件目录。
        verify_files(root, &manifest.native_plugins, |_, plugin| {
            Ok(plugin.into_file_locks())
        })?
    } else {
        // 无会话的写入口需要验证整个目录，同样把句柄保留到提交结束。
        load_components(root, &manifest)?.1
    };
    Ok(CheckedProject {
        manifest,
        bytes,
        _plugin_files: plugin_files,
    })
}

fn read_current_manifest(
    path: &Path,
    expected: Option<&[NativePluginDeclaration]>,
) -> Result<(PathBuf, ProjectManifest, Vec<u8>)> {
    let path = checked_manifest_path(path, project_parent(path))?;
    let bytes = fs::read(&path)?;
    let manifest = decode_manifest(&bytes)?;
    if expected.is_some_and(|expected| expected != manifest.native_plugins.as_slice()) {
        return Err(StoreError::Format(
            "native_plugins 声明已变；请重新打开项目".into(),
        ));
    }
    Ok((path, manifest, bytes))
}

#[cfg(not(windows))]
fn verify_files<T>(
    _root: &Path,
    declarations: &[NativePluginDeclaration],
    _collect: impl FnMut(&str, VerifiedNativePlugin) -> Result<T>,
) -> Result<Vec<T>> {
    if declarations.is_empty() {
        Ok(Vec::new())
    } else {
        Err(StoreError::Format(
            "native_plugins 的 DLL 校验仅支持 Windows".into(),
        ))
    }
}

#[cfg(windows)]
fn verify_files<T>(
    root: &Path,
    declarations: &[NativePluginDeclaration],
    mut collect: impl FnMut(&str, VerifiedNativePlugin) -> Result<T>,
) -> Result<Vec<T>> {
    use std::io::Read;

    use xgc_base::plugin_metadata::MAX_PLUGIN_METADATA_BYTES;
    use xgc_base::{sha256, sha256_reader};

    let mut identities = BTreeSet::new();
    let mut plugins = Vec::with_capacity(declarations.len());
    for declaration in declarations {
        let [metadata, library] = declared_files(declaration);
        let mut open = |artifact: PluginFile<'_>| {
            let opened = artifact.open(root)?;
            if !identities.insert(opened.identity) {
                return Err(artifact.invalid("", "路径重复或指向同一文件"));
            }
            Ok(opened)
        };
        let mut meta_file = open(metadata)?;
        let mut lib_file = open(library)?;
        let mut bytes = Vec::new();
        (&mut meta_file.file)
            .take((MAX_PLUGIN_METADATA_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|err| metadata.io_error(err))?;
        if bytes.len() > MAX_PLUGIN_METADATA_BYTES {
            return Err(metadata.invalid("", "插件描述文件超出 64 KiB"));
        }
        metadata.check_digest(sha256(&bytes))?;
        let library_sha256 = library.check_digest(sha256_reader(&mut lib_file.file))?;
        plugins.push(collect(
            metadata.path,
            VerifiedNativePlugin {
                metadata: meta_file,
                metadata_bytes: bytes,
                library: lib_file,
                library_sha256,
            },
        )?);
    }
    Ok(plugins)
}

#[cfg(windows)]
impl PluginFile<'_> {
    fn io_error(self, error: std::io::Error) -> StoreError {
        StoreError::Io(std::io::Error::new(
            error.kind(),
            format!("native_plugins.{}（{}）：{error}", self.field, self.path),
        ))
    }

    fn check_digest(self, actual: std::io::Result<[u8; 32]>) -> Result<[u8; 32]> {
        let actual = actual.map_err(|error| self.io_error(error))?;
        if actual != self.digest()? {
            return Err(self.invalid("_sha256", "文件 SHA-256 与声明不一致"));
        }
        Ok(actual)
    }

    fn open(self, root: &Path) -> Result<OpenedPluginFile> {
        let relative = self.normalized()?;
        let path = root
            .join(relative)
            .canonicalize()
            .map_err(|err| self.io_error(err))?;
        let not_in_project = || self.invalid("", "必须是项目根目录内的普通文件");
        if !path.starts_with(root) || !path.metadata().map_err(|err| self.io_error(err))?.is_file()
        {
            return Err(not_in_project());
        }
        let file = xgc_base::open_read_shared(&path).map_err(|err| self.io_error(err))?;
        // 复核实际打开的句柄，避免目录在 canonicalize 与 open 之间被替换成外链。
        let (opened, identity) =
            xgc_base::opened_file_location(&file).map_err(|err| self.io_error(err))?;
        if !opened.starts_with(root)
            || !file.metadata().map_err(|err| self.io_error(err))?.is_file()
        {
            return Err(not_in_project());
        }
        Ok(OpenedPluginFile {
            file,
            path: opened,
            identity,
        })
    }
}
