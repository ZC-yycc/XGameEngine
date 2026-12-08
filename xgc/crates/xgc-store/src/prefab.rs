//! 单一预制体定义，以及检查、实例化和组包共用的继承解析。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use xgc_base::path::{is_prefab_path, normalize_project_relative, parse_guid_reference};
use xgc_world::{apply_prefab_overrides, PrefabFieldOverride, Registry, WorldData};

use crate::{decode, encode, load_with_bytes, write_atomic, Result, StoreError};

pub const PREFAB_FORMAT_VERSION: u32 = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "form", rename_all = "snake_case", deny_unknown_fields)]
pub enum PrefabDefinition {
    Flat {
        world: WorldData,
    },
    Variant {
        base: String,
        overrides: Vec<PrefabFieldOverride>,
    },
}

impl PrefabDefinition {
    pub fn into_flat(self) -> Result<WorldData> {
        match self {
            Self::Flat { world } => Ok(world),
            Self::Variant { .. } => Err(StoreError::Format(
                "此操作需要普通预制体，变体须通过项目解析".into(),
            )),
        }
    }
}

pub struct PrefabLayer {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

pub struct ResolvedPrefab {
    pub world: WorldData,
    /// 只有变体需要用自身 GUID 标记实例，实体源 ID 仍由普通基资产拥有。
    pub variant_source: Option<String>,
    /// 目标定义在首项，拥有实体源 ID 的普通基资产在末项。
    pub layers: Vec<PrefabLayer>,
}

pub fn load_prefab(path: &Path) -> Result<PrefabDefinition> {
    load_prefab_with_bytes(path).map(|(definition, _)| definition)
}

pub fn load_prefab_with_bytes(path: &Path) -> Result<(PrefabDefinition, Vec<u8>)> {
    load_with_bytes(path, "prefab")
}

pub fn decode_prefab(bytes: &[u8]) -> Result<PrefabDefinition> {
    decode(bytes, "prefab")
}

pub fn encode_prefab(definition: &PrefabDefinition) -> Result<Vec<u8>> {
    let bytes = encode("prefab", definition)?;
    // JSON 会将非有限数写成 null。用正式定义重读候选，避免发布无法载入的数据。
    decode_prefab(&bytes)?;
    Ok(bytes)
}

pub fn save_prefab(path: &Path, definition: &PrefabDefinition) -> Result<()> {
    write_atomic(path, &encode_prefab(definition)?)
}

/// 项目内的单文件 Apply 和多文件 Apply 共用锁，也核对普通资产改动后的继承。
pub fn save_prefab_if_unchanged(
    path: &Path,
    data: &WorldData,
    expected: &[u8],
    check_dependencies: impl FnOnce(&Path, &Path, &[u8]) -> Result<()>,
) -> Result<()> {
    crate::project::save_value_prefab_if_unchanged(path, data, expected, check_dependencies)
}

/// `guid_path` 和 `identify_variant` 从同一资产目录查唯一身份。`read` 可提供事务候选原文。
pub fn resolve_prefab(
    root: &Path,
    path: &Path,
    registry: &Registry,
    mut guid_path: impl FnMut(&str) -> std::result::Result<PathBuf, String>,
    mut identify_variant: impl FnMut(&Path) -> std::result::Result<String, String>,
    mut read: impl FnMut(&Path) -> Result<Vec<u8>>,
) -> Result<ResolvedPrefab> {
    let root = root.canonicalize()?;
    let mut current = path.to_path_buf();
    let mut paths = BTreeSet::new();
    let mut layers = Vec::new();
    let mut overlays = Vec::new();
    let mut variant_source = None;
    let mut world = loop {
        let path =
            if current.is_absolute() {
                current
            } else {
                let relative = current.to_str().ok_or_else(|| {
                    StoreError::Format(format!("预制体路径不是 UTF-8：{}", current.display()))
                })?;
                root.join(normalize_project_relative(relative).map_err(|err| {
                    StoreError::Format(format!("预制体路径 {relative} 无效：{err}"))
                })?)
            };
        let path = path.canonicalize().map_err(|err| {
            StoreError::Format(format!("无法定位预制体 {}：{err}", path.display()))
        })?;
        if !path.starts_with(&root) || !path.is_file() || !is_prefab_path(&path) {
            return Err(StoreError::Format(format!(
                "预制体必须是项目内的 .prefab.json 文件：{}",
                path.display()
            )));
        }
        if !paths.insert(path.clone()) {
            return Err(StoreError::Format(format!(
                "预制体基资产链存在循环：{}",
                path.display()
            )));
        }
        let bytes = read(&path).map_err(|err| {
            StoreError::Format(format!("读取预制体 {} 失败：{err}", path.display()))
        })?;
        let definition = decode_prefab(&bytes).map_err(|err| {
            StoreError::Format(format!("读取预制体 {} 失败：{err}", path.display()))
        })?;
        if layers.is_empty() && matches!(definition, PrefabDefinition::Variant { .. }) {
            variant_source = Some(identify_variant(&path).map_err(StoreError::Format)?);
        }
        layers.push(PrefabLayer { path, bytes });
        match definition {
            PrefabDefinition::Flat { world } => break world,
            PrefabDefinition::Variant { base, overrides } => {
                if parse_guid_reference(&base).is_none() {
                    return Err(StoreError::Format(format!(
                        "变体基资产必须是完整的 guid:// 引用：{base}"
                    )));
                }
                current = guid_path(&base).map_err(StoreError::Format)?;
                overlays.push(overrides);
            }
        }
    };
    // 先应用离普通资产最近的一层，每层的覆盖都相对于它的直属基资产。
    for (overrides, layer) in overlays.iter().zip(&layers).rev() {
        world = apply_prefab_overrides(&world, overrides, registry).map_err(|message| {
            StoreError::Format(format!("预制体变体 {}：{message}", layer.path.display()))
        })?;
    }
    Ok(ResolvedPrefab {
        world,
        variant_source,
        layers,
    })
}
