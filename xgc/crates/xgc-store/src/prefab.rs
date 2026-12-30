//! 单一预制体定义，以及检查、实例化和组包共用的继承解析。

mod structure;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
pub use structure::{NestedPrefab, PrefabOp};
use xgc_base::EntityId;

use serde::{Deserialize, Serialize};
use xgc_base::path::{is_prefab_path, normalize_project_relative, parse_guid_reference};
use xgc_world::{apply_prefab_overrides, PrefabFieldOverride, Registry, WorldData};

use crate::{decode, encode, write_atomic, Result, StoreError};

pub const PREFAB_FORMAT_VERSION: u32 = 9;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "form", rename_all = "snake_case", deny_unknown_fields)]
pub enum PrefabDefinition {
    Flat {
        world: WorldData,
    },
    Variant {
        base: String,
        structure: Vec<PrefabOp>,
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
    /// 键为外层源 ID，值从外到内依次记录挂载的 GUID 和该层的源 ID。
    pub sources: BTreeMap<EntityId, Vec<(String, EntityId)>>,
    /// 只统计本文件发行的 ID。继承的行不重复占号，已删除的本地 ID 不能再次发行。
    pub owned: BTreeSet<EntityId>,
    pub variant_source: Option<String>,
    /// 目标定义在首项，其余是本次解析实际读取的去重依赖原文。
    pub layers: Vec<PrefabLayer>,
}

pub fn load_prefab(path: &Path) -> Result<PrefabDefinition> {
    load_prefab_with_bytes(path).map(|(definition, _)| definition)
}

pub fn load_prefab_with_bytes(path: &Path) -> Result<(PrefabDefinition, Vec<u8>)> {
    let bytes = std::fs::read(path)?;
    Ok((decode_prefab(&bytes)?, bytes))
}

pub fn decode_prefab(bytes: &[u8]) -> Result<PrefabDefinition> {
    use xgc_world::{Component, PrefabInstance};
    let definition = decode(bytes, "prefab")?;
    if let PrefabDefinition::Flat { world } = &definition {
        if world
            .entities
            .iter()
            .flat_map(|e| &e.components)
            .any(|c| c.component == PrefabInstance::ID)
        {
            return Err(StoreError::Format(
                "资产内不能使用场景来源 prefab.instance，请使用 mount 挂载".into(),
            ));
        }
    }
    Ok(definition)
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
    data: &PrefabDefinition,
    expected: &[u8],
    check_dependencies: impl FnOnce(&Path, &Path, &[u8]) -> Result<()>,
) -> Result<()> {
    crate::project::save_value_prefab_if_unchanged(path, data, expected, check_dependencies)
}

/// 继承和挂载走同一张有向图。显式栈只拒绝当前路径回边，允许不同挂载共享同一份原文。
pub fn resolve_prefab(
    root: &Path,
    path: &Path,
    registry: &Registry,
    guid_path: impl FnMut(&str) -> std::result::Result<PathBuf, String>,
    identify_variant: impl FnMut(&Path) -> std::result::Result<String, String>,
    read: impl FnMut(&Path) -> Result<Vec<u8>>,
) -> Result<ResolvedPrefab> {
    let root = root.canonicalize()?;
    resolve_prefab_graph(
        path,
        registry,
        |p| asset_path(&root, p),
        guid_path,
        identify_variant,
        read,
    )
}

/// 工程使用物理路径检查，运行包使用已验证的清单。两者共用继承、嵌套和循环判定。
pub fn resolve_prefab_graph(
    path: &Path,
    registry: &Registry,
    locate: impl Fn(&Path) -> Result<PathBuf>,
    mut guid_path: impl FnMut(&str) -> std::result::Result<PathBuf, String>,
    mut identify_variant: impl FnMut(&Path) -> std::result::Result<String, String>,
    mut read: impl FnMut(&Path) -> Result<Vec<u8>>,
) -> Result<ResolvedPrefab> {
    let target = locate(path)?;
    let mut pending = vec![(target.clone(), None)];
    let mut visiting = BTreeSet::new();
    let mut completed = BTreeMap::<PathBuf, structure::Expansion>::new();
    let mut paths = BTreeMap::<String, PathBuf>::new();
    let mut layers = Vec::new();
    let mut variant_source = None;
    let mut owned = BTreeSet::new();
    while let Some((path, finish)) = pending.pop() {
        if let Some(definition) = finish {
            let expansion = match definition {
                PrefabDefinition::Flat { world } => structure::Expansion::flat(world),
                PrefabDefinition::Variant {
                    base,
                    structure,
                    overrides,
                } => {
                    let mut result = completed[&paths[&base]].clone();
                    let nested = structure
                        .iter()
                        .filter_map(|op| match op {
                            PrefabOp::Mount { nested } => {
                                Some((nested.guid.as_str(), &completed[&paths[&nested.guid]]))
                            }
                            _ => None,
                        })
                        .collect();
                    let invalid = |message: String| {
                        StoreError::Format(format!("预制体变体 {}：{message}", path.display()))
                    };
                    result.extend(&structure, &nested).map_err(invalid)?;
                    result.world = apply_prefab_overrides(&result.world, &overrides, registry)
                        .map_err(invalid)?;
                    result
                }
            };
            visiting.remove(&path);
            completed.insert(path, expansion);
            continue;
        }
        if completed.contains_key(&path) {
            continue;
        }
        if !visiting.insert(path.clone()) {
            return Err(StoreError::Format(format!(
                "预制体基资产链存在循环：{}",
                path.display()
            )));
        }
        let invalid = |err: StoreError| {
            StoreError::Format(format!("读取预制体 {} 失败：{err}", path.display()))
        };
        let bytes = read(&path).map_err(invalid)?;
        let definition = decode_prefab(&bytes).map_err(invalid)?;
        if path == target {
            owned = definition.owned_ids();
            if matches!(definition, PrefabDefinition::Variant { .. }) {
                variant_source = Some(identify_variant(&path).map_err(StoreError::Format)?);
            }
        }
        layers.push(PrefabLayer {
            path: path.clone(),
            bytes,
        });
        let mut dependencies = Vec::new();
        for reference in definition.dependencies() {
            if parse_guid_reference(reference).is_none() {
                return Err(StoreError::Format(format!(
                    "变体基资产或嵌套资产必须是完整的 guid:// 引用：{reference}"
                )));
            }
            if !paths.contains_key(reference) {
                let file = guid_path(reference).map_err(StoreError::Format)?;
                paths.insert(reference.to_owned(), locate(&file)?);
            }
            dependencies.push(paths[reference].clone());
        }
        pending.push((path, Some(definition)));
        pending.extend(dependencies.into_iter().rev().map(|path| (path, None)));
    }
    let result = completed.remove(&target).expect("目标解析完成");
    Ok(ResolvedPrefab {
        world: result.world,
        sources: result.sources,
        owned,
        variant_source,
        layers,
    })
}

fn asset_path(root: &Path, path: &Path) -> Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        let relative = path.to_str().ok_or_else(|| {
            StoreError::Format(format!("预制体路径不是 UTF-8：{}", path.display()))
        })?;
        root.join(
            normalize_project_relative(relative)
                .map_err(|err| StoreError::Format(format!("预制体路径 {relative} 无效：{err}")))?,
        )
    };
    let path = path
        .canonicalize()
        .map_err(|err| StoreError::Format(format!("无法定位预制体 {}：{err}", path.display())))?;
    if !path.starts_with(root) || !path.is_file() || !is_prefab_path(&path) {
        return Err(StoreError::Format(format!(
            "预制体必须是项目内的 .prefab.json 文件：{}",
            path.display()
        )));
    }
    Ok(path)
}
