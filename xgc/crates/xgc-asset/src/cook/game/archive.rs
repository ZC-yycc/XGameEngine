//! 文件布局为版本标记、索引长度、索引摘要、程序摘要、索引、按清单顺序存放的原文。
//! 仅程序摘要在写入启动资源之后产生，不参与索引计算，避免程序和资源包循环引用。
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::super::{
    manifest, publisher, verify_manifest, CookManifest, CookedFile, VerifiedPackage,
};
use super::GameLaunch;
use crate::{content_digest, is_link};

const MAGIC: &[u8; 8] = b"XGPAK\0\x01\0";
const LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    name: String,
    version: String,
    publisher: Option<String>,
    proof: Option<Vec<u8>>,
    notices: String,
    manifest: CookManifest,
}

fn io(e: std::io::Error) -> String {
    format!("游戏资源包读写失败：{e}")
}

fn executable(path: &Path) -> Result<CookedFile, String> {
    let meta = fs::symlink_metadata(path).map_err(io)?;
    if !meta.is_file() || is_link(&meta) {
        return Err("启动程序必须为普通文件".into());
    }
    let mut hash = blake3::Hasher::new();
    hash.update_reader(File::open(path).map_err(io)?)
        .map_err(io)?;
    Ok(CookedFile {
        path: path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("无效的启动程序名")?
            .into(),
        size: meta.len(),
        hash: hash.finalize().to_hex().to_string(),
    })
}

/// 只签已完整验证的组包清单。构建者写入的信任依据始终位于启动程序内。
pub fn assemble(
    cooked: &Path,
    dir: &Path,
    app: &mut GameLaunch,
    notices: String,
    key: Option<&Path>,
    launch: impl FnOnce(&Path, &GameLaunch) -> Result<(), String>,
) -> Result<(), String> {
    let manifest = verify_manifest(cooked)
        .map_err(|e| e.join("\n"))?
        .ok_or("缺少运行包")?;
    let signed = key
        .map(|key| publisher::sign_verified(&manifest, key))
        .transpose()?;
    let (public, proof) = signed.unzip();
    app.publisher = public;
    app.package.clone_from(&manifest.signature);
    let index = Index {
        name: app.name.clone(),
        version: app.version.clone(),
        publisher: app.publisher.clone(),
        proof,
        notices,
        manifest,
    };
    let bytes = serde_json::to_vec(&index).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err("游戏包索引超过 64 MiB".into());
    }
    app.index = content_digest(&bytes);
    let exe = dir.join(app.executable()?);
    launch(&exe, app)?;
    let mut writer = File::create_new(exe.with_extension("xgpak")).map_err(io)?;
    for block in [
        MAGIC.as_slice(),
        &(bytes.len() as u64).to_le_bytes(),
        app.index.as_bytes(),
        executable(&exe)?.hash.as_bytes(),
        &bytes,
    ] {
        writer.write_all(block).map_err(io)?;
    }
    for file in &index.manifest.files {
        writer.write_all(&file.read_verified(cooked)?).map_err(io)?;
    }
    writer.sync_all().map_err(io)
}

#[derive(Debug)]
pub(crate) struct Payload {
    file: Mutex<File>,
    offsets: Vec<u64>,
}

impl Payload {
    pub(crate) fn read_path(&self, manifest: &CookManifest, path: &str) -> Result<Vec<u8>, String> {
        let i = manifest
            .files
            .binary_search_by(|f| f.path.as_str().cmp(path))
            .map_err(|_| format!("manifest 未登记文件：{path}"))?;
        self.read(i, &manifest.files[i])
    }

    pub(crate) fn read(&self, i: usize, entry: &CookedFile) -> Result<Vec<u8>, String> {
        self.read_checked(i, entry, &mut Default::default(), &mut || Ok(()))
    }

    pub(crate) fn read_checked(
        &self,
        i: usize,
        entry: &CookedFile,
        accounting: &mut crate::ReadAccounting,
        check: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        let bytes = {
            let start = std::time::Instant::now();
            let mut file = self.file.lock().map_err(|_| "游戏包读取中断")?;
            accounting.lock_wait_ns += start.elapsed().as_nanos() as u64;
            check()?;
            file.seek(SeekFrom::Start(self.offsets[i])).map_err(io)?;
            crate::read_path::read_exact_chunks(&mut *file, entry.size, accounting, check)?
        };
        entry.check_bytes(&bytes)?;
        Ok(bytes)
    }
}

pub struct Archive {
    path: PathBuf,
    index: Index,
    payload: Arc<Payload>,
    pub(super) digest: String,
    pub(super) exe: CookedFile,
    pub(super) size: u64,
}

impl Archive {
    /// 独立游戏传入启动资源。开发工具可单独检查配对文件，此时不授予任何执行权限。
    pub fn open(path: &Path, app: Option<&GameLaunch>) -> Result<Self, String> {
        let meta = fs::symlink_metadata(path).map_err(io)?;
        if !meta.is_file() || is_link(&meta) || path.extension().is_none_or(|s| s != "xgpak") {
            return Err("需要普通 .xgpak 文件".into());
        }
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // 持有句柄期间只允许其它读者，不能换掉已验过的载荷。
            options.share_mode(1);
        }
        let mut file = options.open(path).map_err(io)?;
        let size = file.metadata().map_err(io)?.len();
        let mut header = [0; 144];
        file.read_exact(&mut header).map_err(io)?;
        if &header[..8] != MAGIC {
            return Err("游戏资源包格式或版本不受支持".into());
        }
        let len = u64::from_le_bytes(header[8..16].try_into().unwrap());
        if len > LIMIT || len + header.len() as u64 > size {
            return Err("游戏包索引长度越界".into());
        }
        let mut bytes = vec![0; len as usize];
        file.read_exact(&mut bytes).map_err(io)?;
        let digest = content_digest(&bytes);
        if digest.as_bytes() != &header[16..80] || app.is_some_and(|a| a.index != digest) {
            return Err("游戏资源索引与启动程序不匹配".into());
        }
        let index: Index =
            serde_json::from_slice(&bytes).map_err(|e| format!("游戏包索引无效：{e}"))?;
        let exe = executable(&path.with_extension("exe"))?;
        if path.file_stem().and_then(|s| s.to_str()) != Some(&index.name)
            || exe.hash.as_bytes() != &header[80..]
            || app.is_some_and(|a| {
                a.name != index.name
                    || a.version != index.version
                    || a.package != index.manifest.signature
                    || a.publisher != index.publisher
            })
        {
            return Err("游戏程序与资源包不匹配".into());
        }
        manifest::validate_manifest(&index.manifest)?;
        match (&index.publisher, &index.proof) {
            (Some(key), Some(bytes)) => {
                publisher::PublisherProof::from_bytes(key, bytes)?.verify(&index.manifest)?;
            }
            (None, None) => {}
            _ => return Err("缺少发布者或签名".into()),
        }
        let mut end = file.stream_position().map_err(io)?;
        let mut offsets = Vec::with_capacity(index.manifest.files.len());
        for entry in &index.manifest.files {
            offsets.push(end);
            end = end
                .checked_add(entry.size)
                .filter(|&n| n <= size)
                .ok_or("游戏包内容越界")?;
        }
        if end != size {
            return Err("游戏包尾部有额外内容".into());
        }
        Ok(Self {
            path: path.into(),
            digest,
            exe,
            index,
            size,
            payload: Arc::new(Payload {
                file: Mutex::new(file),
                offsets,
            }),
        })
    }

    pub fn version(&self) -> &str {
        &self.index.version
    }
    pub fn publisher(&self) -> Option<&str> {
        self.index.publisher.as_deref()
    }
    pub fn notices(&self) -> &str {
        &self.index.notices
    }
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 开包后仍须逐项核验，直接把选中的入口原文和同一只读句柄交给运行时。
    pub fn verify(
        self,
        proof: Option<&publisher::PublisherProof>,
        select: impl FnOnce(&CookManifest) -> Option<&str>,
    ) -> Result<VerifiedPackage, Vec<String>> {
        if let Some(proof) = proof {
            proof.verify(&self.index.manifest).map_err(|e| vec![e])?;
        }
        manifest::verify_contents(&self.path, self.index.manifest, Some(self.payload), select)
    }
}
