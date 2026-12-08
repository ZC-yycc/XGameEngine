//! 插件目录只消费已验证的字节。校验不是授权，也不需要 OS 装载原生库。

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::Path;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use xgc_world::ProjectComponents;

use super::{
    checked_manifest_path, decode_manifest, lock_project, prefab_apply, project_parent,
    ProjectManifest, ProjectSession,
};
use crate::{Result, StoreError};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativePluginDeclaration {
    pub metadata: String,
    pub library: String,
    pub metadata_sha256: String,
    pub library_sha256: String,
}

#[derive(Clone, Copy)]
struct PluginFile<'a> {
    field: &'static str,
    path: &'a str,
    sha256: &'a str,
}

impl NativePluginDeclaration {
    fn files(&self) -> [PluginFile<'_>; 2] {
        [
            PluginFile {
                field: "metadata",
                path: &self.metadata,
                sha256: &self.metadata_sha256,
            },
            PluginFile {
                field: "library",
                path: &self.library,
                sha256: &self.library_sha256,
            },
        ]
    }
}

impl PluginFile<'_> {
    fn normalized(self, manifest: &ProjectManifest) -> Result<String> {
        manifest.normalized(&format!("native_plugins.{}", self.field), self.path)
    }

    fn digest(self) -> Result<[u8; 32]> {
        fn nibble(byte: u8) -> Option<u8> {
            match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                _ => None,
            }
        }
        let error = || self.invalid("_sha256", "SHA-256 必须是 64 位小写十六进制");
        let bytes = self.sha256.as_bytes();
        let mut digest = [0; 32];
        if bytes.len() != digest.len() * 2 {
            return Err(error());
        }
        for (byte, &[hi, lo]) in digest.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *byte = (nibble(hi).ok_or_else(error)? << 4) | nibble(lo).ok_or_else(error)?;
        }
        Ok(digest)
    }

    fn invalid(self, suffix: &str, reason: &str) -> StoreError {
        StoreError::Format(format!(
            "native_plugins.{}{suffix}（{}）：{reason}",
            self.field, self.path
        ))
    }
}

pub(super) fn validate_declarations(manifest: &ProjectManifest) -> Result<()> {
    let mut paths = BTreeSet::new();
    for artifact in manifest
        .native_plugins
        .iter()
        .flat_map(NativePluginDeclaration::files)
    {
        let path = artifact.normalized(manifest)?;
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
) -> Result<(Option<ProjectComponents>, Vec<File>)> {
    if manifest.native_plugins.is_empty() {
        return Ok((None, Vec::new()));
    }
    let mut descriptions = Vec::with_capacity(manifest.native_plugins.len());
    let files = verify_files(root, manifest, |path, bytes| {
        let description =
            xgc_base::plugin_metadata::parse_plugin_metadata(bytes).map_err(|err| {
                StoreError::Format(format!("native_plugins.metadata（{path}）：{err}"))
            })?;
        descriptions.push(description);
        Ok(())
    })?;
    let components = ProjectComponents::from_plugin_metadata(&descriptions)
        .map_err(|err| StoreError::Format(format!("native_plugins：{err}")))?;
    Ok((Some(components), files))
}

pub(super) struct CheckedProject {
    pub(super) manifest: ProjectManifest,
    pub(super) bytes: Vec<u8>,
    // 写边界保留同一批只读句柄，避免在检查与提交之间修改插件文件。
    _plugin_files: Vec<File>,
}

impl ProjectSession {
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
    let path = checked_manifest_path(path, project_parent(path))?;
    let bytes = fs::read(&path)?;
    let manifest = decode_manifest(&bytes)?;
    let root = project_parent(&path);
    let plugin_files = if let Some(expected) = expected {
        if expected != manifest.native_plugins.as_slice() {
            return Err(StoreError::Format(
                "native_plugins 声明已变；请重新打开项目".into(),
            ));
        }
        // 相同声明还要再次核对原始字节。不重建已经打开的组件目录。
        verify_files(root, &manifest, |_, _| Ok(()))?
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

#[cfg(not(windows))]
fn verify_files(
    _root: &Path,
    manifest: &ProjectManifest,
    _consume: impl FnMut(&str, &[u8]) -> Result<()>,
) -> Result<Vec<File>> {
    if manifest.native_plugins.is_empty() {
        Ok(Vec::new())
    } else {
        Err(StoreError::Format(
            "native_plugins 的 DLL 校验仅支持 Windows".into(),
        ))
    }
}

#[cfg(windows)]
fn verify_files(
    root: &Path,
    manifest: &ProjectManifest,
    mut consume: impl FnMut(&str, &[u8]) -> Result<()>,
) -> Result<Vec<File>> {
    use std::io::Read;

    use xgc_base::plugin_metadata::MAX_PLUGIN_METADATA_BYTES;
    use xgc_base::{sha256, sha256_reader};

    let mut identities = BTreeSet::new();
    let mut files = Vec::new();
    for declaration in &manifest.native_plugins {
        let [metadata, library] = declaration.files();
        let mut open = |artifact: PluginFile<'_>| {
            let (file, identity) = artifact.open(root, manifest)?;
            if !identities.insert(identity) {
                return Err(artifact.invalid("", "路径重复或指向同一文件"));
            }
            Ok(file)
        };
        let mut meta_file = open(metadata)?;
        let mut lib_file = open(library)?;
        let mut bytes = Vec::new();
        (&mut meta_file)
            .take((MAX_PLUGIN_METADATA_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|err| metadata.io_error(err))?;
        if bytes.len() > MAX_PLUGIN_METADATA_BYTES {
            return Err(metadata.invalid("", "插件描述文件超出 64 KiB"));
        }
        metadata.check_digest(sha256(&bytes))?;
        library.check_digest(sha256_reader(&mut lib_file))?;
        consume(metadata.path, &bytes)?;
        files.extend([meta_file, lib_file]);
    }
    Ok(files)
}

#[cfg(windows)]
impl PluginFile<'_> {
    fn io_error(self, error: std::io::Error) -> StoreError {
        StoreError::Io(std::io::Error::new(
            error.kind(),
            format!("native_plugins.{}（{}）：{error}", self.field, self.path),
        ))
    }

    fn check_digest(self, actual: std::io::Result<[u8; 32]>) -> Result<()> {
        if actual.map_err(|error| self.io_error(error))? != self.digest()? {
            return Err(self.invalid("_sha256", "文件 SHA-256 与声明不一致"));
        }
        Ok(())
    }

    fn open(
        self,
        root: &Path,
        manifest: &ProjectManifest,
    ) -> Result<(File, xgc_base::FileIdentity)> {
        let relative = self.normalized(manifest)?;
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
        Ok((file, identity))
    }
}
