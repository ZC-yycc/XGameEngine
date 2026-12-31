//! XGC 持久化：版本化 JSON 包络 + 原子写。
//!
//! 落盘先写同目录临时文件并 `sync_all`，再替换目标。替换失败时保留原文件，
//! 项目多文件事务在替换之前另行发布可恢复日志。

#![deny(unsafe_code)]

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use xgc_world::{Journal, WorldData};

// 预制体定义单独版本化。
pub const WORLD_FORMAT_VERSION: u32 = 7;

mod binary;
mod world_rows;
pub use world_rows::restore_world_json;
mod savegame;
mod user_data;
pub use binary::{
    decode_world, encode_world, load_world_binary, restore_world_binary, save_world_binary,
};
pub use savegame::{
    delete_save, list_saves, read_save, save_exists, save_slot_path, save_slot_relative,
    write_save, SaveError, SaveReceipt, SaveWriteTimes, SAVE_DIR, SAVE_EXTENSION,
};
pub use user_data::{DataScope, UserData};

mod prefab;
pub use prefab::{
    decode_prefab, encode_prefab, load_prefab, load_prefab_with_bytes, resolve_prefab,
    resolve_prefab_graph, save_prefab, save_prefab_if_unchanged, NestedPrefab, PrefabDefinition,
    PrefabLayer, PrefabOp, ResolvedPrefab, PREFAB_FORMAT_VERSION,
};
pub use xgc_base::path::is_prefab_path;
pub use xgc_base::scene_catalog::{SceneCatalog, SceneFile};

pub mod project;
pub use project::{
    audit_native_plugin_files, check_native_plugin_grants, load_project, save_project,
    NativePluginDeclaration, NativePluginGrant, ProjectContent, ProjectManifest, ProjectSession,
    VerifiedNativePlugin, PROJECT_FORMAT_VERSION,
};

#[derive(Debug)]
pub enum StoreError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Format(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "IO 错误：{err}"),
            Self::Json(err) => write!(f, "JSON 错误：{err}"),
            Self::Format(message) => write!(f, "格式错误：{message}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Json(err) => Some(err),
            Self::Format(_) => None,
        }
    }
}

impl From<std::io::Error> for StoreError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

type Result<T> = std::result::Result<T, StoreError>;

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    format_version: u32,
    kind: String,
    payload: T,
}

pub fn save_world(path: &Path, data: &WorldData) -> Result<()> {
    save_world_with_bytes(path, data).map(drop)
}

/// 返回同一次保存的原文，供编辑器建立磁盘基准。
pub fn save_world_with_bytes(path: &Path, data: &WorldData) -> Result<Vec<u8>> {
    save(path, "world", data)
}

/// 独立快照没有项目的加载基准，不能覆盖登记场景。
pub fn save_snapshot(path: &Path, data: &WorldData) -> Result<()> {
    save_snapshot_with_bytes(path, data).map(drop)
}

pub fn save_snapshot_with_bytes(path: &Path, data: &WorldData) -> Result<Vec<u8>> {
    ensure_standalone(path)?;
    save_world_with_bytes(path, data)
}

fn ensure_standalone(path: &Path) -> Result<()> {
    if let Some((_, scene)) = ProjectSession::containing_scene(path)? {
        return Err(StoreError::Format(format!(
            "{scene} 是已登记场景；请先打开场景再保存"
        )));
    }
    Ok(())
}

/// 已打开的独立场景也有加载原文，写入前复核，避免多窗口静默互相覆盖。
pub fn save_snapshot_if_unchanged(
    path: &Path,
    data: &WorldData,
    expected: &[u8],
) -> Result<Vec<u8>> {
    ensure_standalone(path)?;
    replace_world_if_unchanged(path, data, expected)
}

/// 新文件没有可核对的旧版本。把同目录中已经写完整的临时文件发布到空闲文件名，
/// 即使另一个窗口在写入期间占用了目标，也不会覆盖已有内容。
pub fn create_snapshot(path: &Path, data: &WorldData) -> Result<Vec<u8>> {
    ensure_standalone(path)?;
    let bytes = checked_document_bytes("world", data)?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    create_document(path, &bytes)?;
    Ok(bytes)
}

/// 同目录暂存完成后再创建新文件，目标已存在时保留其原文。
pub fn create_document(path: &Path, bytes: &[u8]) -> Result<()> {
    stage_and_replace(path, bytes, |temp| match fs::hard_link(temp, path) {
        Ok(()) => {
            let _ = fs::remove_file(temp);
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(StoreError::Format("目标文件已存在，请换一个文件名".into()))
        }
        Err(err) => Err(err.into()),
    })
}

pub fn load_world(path: &Path) -> Result<WorldData> {
    load_world_with_bytes(path).map(|(data, _)| data)
}

pub fn load_world_with_bytes(path: &Path) -> Result<(WorldData, Vec<u8>)> {
    load_with_bytes(path, "world")
}

/// 对内存中的原文执行与文件读取相同的版本和类型校验。
pub fn decode_world_json(bytes: &[u8]) -> Result<WorldData> {
    decode(bytes, "world")
}

fn replace_world_if_unchanged(path: &Path, data: &WorldData, expected: &[u8]) -> Result<Vec<u8>> {
    let bytes = checked_document_bytes("world", data)?;
    write_atomic_checked(
        path,
        &bytes,
        Some((expected, "场景已被外部修改；请重新打开场景")),
    )?;
    Ok(bytes)
}

pub fn save_journal(path: &Path, journal: &Journal) -> Result<()> {
    save(path, "journal", journal).map(drop)
}

pub fn load_journal(path: &Path) -> Result<Journal> {
    load_with_bytes(path, "journal").map(|(data, _)| data)
}

fn save<T: Serialize>(path: &Path, kind: &str, payload: &T) -> Result<Vec<u8>> {
    let bytes = encode(kind, payload)?;
    write_atomic(path, &bytes)?;
    Ok(bytes)
}

fn encode<T: Serialize>(kind: &str, payload: &T) -> Result<Vec<u8>> {
    let envelope = Envelope {
        format_version: document_version(kind),
        kind: kind.to_string(),
        payload,
    };
    if kind == "world" {
        let mut serializer = serde_json::Serializer::with_formatter(
            Vec::new(),
            world_rows::WorldFormatter::default(),
        );
        envelope.serialize(&mut serializer)?;
        Ok(serializer.into_inner())
    } else {
        Ok(serde_json::to_vec_pretty(&envelope)?)
    }
}

fn checked_document_bytes(kind: &str, data: &WorldData) -> Result<Vec<u8>> {
    let bytes = encode(kind, data)?;
    // serde_json 会把非有限浮点写成 null，先确认候选文件仍能加载。
    decode::<WorldData>(&bytes, kind)?;
    Ok(bytes)
}

fn load_with_bytes<T: DeserializeOwned>(path: &Path, expected_kind: &str) -> Result<(T, Vec<u8>)> {
    let bytes = fs::read_to_string(path)?.into_bytes();
    let data = decode(&bytes, expected_kind)?;
    Ok((data, bytes))
}

fn decode<T: DeserializeOwned>(bytes: &[u8], expected_kind: &str) -> Result<T> {
    checked_payload(bytes, expected_kind, serde_json::from_slice(bytes))
}

fn checked_payload<T>(
    bytes: &[u8],
    expected_kind: &str,
    decoded: serde_json::Result<Envelope<T>>,
) -> Result<T> {
    let envelope = match decoded {
        Ok(envelope) => envelope,
        Err(error) => {
            // 旧 payload 不能构造当前类型，仍要用包络给出准确的版本或类型诊断。
            if let Ok(header) = serde_json::from_slice::<Envelope<IgnoredAny>>(bytes) {
                header.check(expected_kind)?;
            }
            return Err(error.into());
        }
    };
    envelope.check(expected_kind)?;
    Ok(envelope.payload)
}

impl<T> Envelope<T> {
    fn check(&self, expected_kind: &str) -> Result<()> {
        if self.kind != expected_kind {
            return Err(StoreError::Format(format!(
                "文件类型是 {}，期望 {expected_kind}",
                self.kind
            )));
        }
        let expected_version = document_version(expected_kind);
        if self.format_version != expected_version {
            return Err(StoreError::Format(format!(
                "格式版本 {} 不受支持（当前 {expected_version}）",
                self.format_version
            )));
        }
        Ok(())
    }
}

fn document_version(kind: &str) -> u32 {
    if kind == "prefab" {
        PREFAB_FORMAT_VERSION
    } else {
        WORLD_FORMAT_VERSION
    }
}

/// 同目录暂存后替换，用于无需合并的独占数据（如个人配置）。工程修改仍须经相应的冲突检查。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    write_atomic_checked(path, bytes, None)
}

fn write_atomic_checked(path: &Path, bytes: &[u8], expected: Option<(&[u8], &str)>) -> Result<()> {
    replace_atomic(path, bytes, expected, None)
}

fn replace_atomic(
    path: &Path,
    bytes: &[u8],
    expected: Option<(&[u8], &str)>,
    times: Option<&mut SaveWriteTimes>,
) -> Result<()> {
    write_with_replace(path, bytes, expected, times, |from, to| {
        fs::rename(from, to)
    })
}

fn write_with_replace(
    path: &Path,
    bytes: &[u8],
    expected: Option<(&[u8], &str)>,
    times: Option<&mut SaveWriteTimes>,
    replace: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<()> {
    if let Some((expected, conflict)) = expected {
        check_bytes(path, expected, conflict)?;
        if expected == bytes {
            return Ok(());
        }
    } else if fs::read(path).is_ok_and(|existing| existing == bytes) {
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    stage_atomic(path, bytes, times, |temp| {
        if let Some((expected, conflict)) = expected {
            check_bytes(path, expected, conflict)?;
        }
        // 替换失败时只清理临时文件。先删目标再试会让一次写入失败同时丢掉旧档。
        replace(temp, path)?;
        Ok(())
    })
}

fn stage_and_replace(
    path: &Path,
    bytes: &[u8],
    replace: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    stage_atomic(path, bytes, None, replace)
}

fn stage_atomic(
    path: &Path,
    bytes: &[u8],
    times: Option<&mut SaveWriteTimes>,
    replace: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let opened = times.as_ref().map(|_| std::time::Instant::now());
    let temp = temp_path(path);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let created = opened.map(|_| std::time::Instant::now());
    let staged = file.write_all(bytes);
    let written = opened.map(|_| std::time::Instant::now());
    let staged = staged.and_then(|()| file.sync_all());
    let synced = opened.map(|_| std::time::Instant::now());
    drop(file);
    let closed = opened.map(|_| std::time::Instant::now());
    let result = staged
        .map_err(StoreError::from)
        .and_then(|()| replace(&temp));
    if let (Some(t), Some(a), Some(b), Some(c), Some(d), Some(e)) =
        (times, opened, created, written, synced, closed)
    {
        t.create_ns = (b - a).as_nanos() as u64;
        t.write_ns = (c - b).as_nanos() as u64;
        t.sync_ns = (d - c).as_nanos() as u64;
        t.close_ns = (e - d).as_nanos() as u64;
        t.replace_ns = e.elapsed().as_nanos() as u64;
        t.replaced = result.is_ok();
    }
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn check_bytes(path: &Path, expected: &[u8], conflict: &str) -> Result<()> {
    if fs::read(path)? != expected {
        return Err(StoreError::Format(conflict.into()));
    }
    Ok(())
}

fn temp_path(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "xgc".to_string());
    path.with_file_name(format!("{name}.tmp.{}.{counter}", std::process::id()))
}

#[test]
fn denied_replacement_keeps_the_previous_save() {
    // 只让最终的替换操作失败。目录可写，旧文件可删除，不能靠只读属性保护它。
    let dir = temp_path(&std::env::temp_dir().join("xgc-denied-save"));
    fs::create_dir(&dir).unwrap();
    let slot = dir.join("ridge.sav");
    fs::write(&slot, b"checkpoint 1").unwrap();
    let result = write_with_replace(&slot, b"checkpoint 2", None, None, |temp, target| {
        assert_eq!(target, slot);
        assert_eq!(fs::read(temp).unwrap(), b"checkpoint 2");
        Err(std::io::ErrorKind::PermissionDenied.into())
    });
    assert!(result.is_err());
    assert_eq!(
        fs::read(&slot).ok().as_deref(),
        Some(b"checkpoint 1".as_slice())
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_file(slot).unwrap();
    fs::remove_dir(dir).unwrap();
}
