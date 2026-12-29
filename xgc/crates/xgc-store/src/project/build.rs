//! 编辑器和命令行共享 Windows 导出配置，签发密钥与插件授权永远不来自项目。
use super::{is_link, ProjectSession};
use crate::{create_document, write_atomic_checked, Result, StoreError};
use serde::{Deserialize, Serialize};
use std::fs;
use xgc_base::{path::normalize_project_relative, render_settings::QualityPreset};

const FILE: &str = "export.windows.json";
const LIMIT: u64 = 65536;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowsProfile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<QualityPreset>,
    #[serde(default)]
    pub diagnostics: bool,
}

#[derive(Debug)]
pub struct ProfileDocument {
    profile: WindowsProfile,
    source: Option<Vec<u8>>,
}

impl ProfileDocument {
    pub fn profile(&self) -> &WindowsProfile {
        &self.profile
    }

    /// 已读入的选项传给导出进程复核，保留窗口和 CLI 各自的读盘边界。
    pub fn revision(&self, session: &ProjectSession) -> String {
        let mut project = session.manifest().clone();
        // 另一窗口单独领号不改变构建配置。
        project.next_entity_id = 0;
        let mut hash = blake3::Hasher::new();
        hash.update(&serde_json::to_vec(&project).expect("项目清单序列化"));
        if let Some(bytes) = &self.source {
            hash.update(bytes);
        }
        hash.finalize().to_hex().to_string()
    }

    pub fn matches_disk(&self, session: &ProjectSession) -> Result<bool> {
        let current = session.checked_authoring_manifest()?;
        session.check_configuration(&current.manifest)?;
        Ok(session.build_file(FILE, LIMIT)? == self.source)
    }
}

impl ProjectSession {
    /// 导出只读取项目内的普通文件。逐段拒绝符号链接和 Windows 目录联接。
    pub fn build_file(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        if normalize_project_relative(name).as_deref() != Ok(name) {
            return Err(StoreError::Format(format!("工程文件路径无效：{name}")));
        }
        let mut path = self.root().to_path_buf();
        for part in name.split('/') {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e.into()),
                Ok(m) if is_link(&m) => {
                    return Err(StoreError::Format(format!("{name} 不能含链接")))
                }
                Ok(_) => {}
            }
        }
        let file = fs::metadata(&path)?;
        if !file.is_file() || file.len() > limit {
            return Err(StoreError::Format(format!("{name} 无效或超过大小限制")));
        }
        Ok(Some(fs::read(path)?))
    }

    pub fn windows_profile(&self) -> Result<ProfileDocument> {
        let source = self.build_file(FILE, LIMIT)?;
        let profile = match &source {
            Some(data) => serde_json::from_slice(data)
                .map_err(|err| StoreError::Format(format!("{FILE}：{err}")))?,
            None => WindowsProfile::default(),
        };
        Ok(ProfileDocument { profile, source })
    }

    /// 只提交固定文件名。新增时要求目标不存在，替换时再次对比原始字节。
    pub fn save_windows_profile(
        &self,
        document: &ProfileDocument,
        profile: &WindowsProfile,
    ) -> Result<ProfileDocument> {
        const CONFLICT: &str = "导出配置已被外部修改";
        let mut bytes = serde_json::to_vec_pretty(profile)
            .map_err(|err| StoreError::Format(err.to_string()))?;
        bytes.push(b'\n');
        if bytes.len() as u64 > LIMIT {
            return Err(StoreError::Format("导出配置超过大小限制".into()));
        }
        let (_lock, current) = self.lock_current_project()?;
        self.check_configuration(&current.manifest)?;
        if self.build_file(FILE, LIMIT)? != document.source {
            return Err(StoreError::Format(CONFLICT.into()));
        }
        let file = self.root().join(FILE);
        match &document.source {
            Some(old) => write_atomic_checked(&file, &bytes, Some((old, CONFLICT)))?,
            None => create_document(&file, &bytes)?,
        }
        Ok(ProfileDocument {
            profile: profile.clone(),
            source: Some(bytes),
        })
    }
}
