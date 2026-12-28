//! 发送方只拿基包清单，接收方只拿完整基包与增量。两端都从相同的清单推导差集，
//! 不接受独立的删除指令、路径映射或可在运行时叠加的补丁挂载点。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::manifest::{check_entries, read_package_file, validate_manifest};
use super::output::{finish_package, write_file};
use super::publish::{output_path, reject_nested_package, resolve_path, within, PackTarget};
use super::publisher::PublisherProof;
use super::{verify_manifest, CookManifest, CookedFile};

pub(super) const HEADER: &str = "delta.json";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Delta<T> {
    version: u32,
    base: String,
    target: T,
}

pub(super) fn blob(file: &CookedFile) -> String {
    format!("blobs/{}", file.hash)
}

fn read(dir: &Path) -> Result<Delta<CookManifest>, String> {
    let header = read_package_file(dir, HEADER)?;
    let delta: Delta<CookManifest> =
        serde_json::from_slice(&header).map_err(|e| format!("读取 delta.json 失败：{e}"))?;
    if delta.version != VERSION {
        return Err(format!("不支持的增量版本：{}", delta.version));
    }
    validate_manifest(&delta.target)?;
    Ok(delta)
}

// 只按内容复用，换目录或改名不传原文。基包中相同内容选路径顺序的第一项。
fn sources<'a>(
    dir: &Path,
    base: &'a CookManifest,
    delta: &Delta<CookManifest>,
) -> Result<BTreeMap<&'a str, &'a CookedFile>, String> {
    if delta.base != base.signature
        || std::mem::discriminant(&base.content) != std::mem::discriminant(&delta.target.content)
    {
        return Err("增量与基包不匹配".into());
    }
    let mut sources = BTreeMap::new();
    for file in &base.files {
        sources.entry(file.hash.as_str()).or_insert(file);
    }
    let blobs: BTreeSet<_> = delta
        .target
        .files
        .iter()
        .filter(|file| !sources.contains_key(file.hash.as_str()))
        .map(blob)
        .collect();
    check_entries(dir, HEADER, blobs.iter().map(String::as_str), false)?;
    Ok(sources)
}

fn read_blob(dir: &Path, file: &CookedFile) -> Result<Vec<u8>, String> {
    let bytes = read_package_file(dir, &blob(file))?;
    file.check_bytes(&bytes)?;
    Ok(bytes)
}

pub(super) fn write(dir: &Path, base: &CookManifest, target: &CookManifest) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&Delta {
        version: VERSION,
        base: base.signature.clone(),
        target,
    })
    .map_err(|e| format!("增量序列化失败：{e}"))?;
    write_file(&dir.join(HEADER), &bytes)?;
    let delta = read(dir)?;
    if &delta.target != target {
        return Err("回读的增量目标与暂存清单不同".into());
    }
    let known = sources(dir, base, &delta)?;
    let mut checked = BTreeSet::new();
    for file in &target.files {
        if !known.contains_key(file.hash.as_str()) && checked.insert(&file.hash) {
            read_blob(dir, file)?;
        }
    }
    Ok(())
}

/// 先按目标清单在同级暂存目录重建，再走全量发布的回读、加锁和事务恢复。
/// 复制已复核的字节，不能硬链接到冻结包，否则后续写入会同时改变两份发布物。
pub fn apply_delta(
    base: &Path,
    delta_dir: &Path,
    out: &Path,
    proof: Option<&PublisherProof>,
) -> Result<(CookManifest, Option<String>), String> {
    let delta = read(delta_dir)?;
    if let Some(proof) = proof {
        proof.verify(&delta.target)?;
    }
    let output = output_path(out)?;
    reject_nested_package(&output)?;
    let base_path = resolve_path(base)?;
    let in_place = within(&output, &base_path) && within(&base_path, &output);
    if !in_place && within(&output, &base_path) || within(&output, &resolve_path(delta_dir)?) {
        return Err("增量输出与输入目录重叠".into());
    }
    let inputs = [base];
    let target = PackTarget::prepare_for(
        delta_dir,
        if in_place { &[] } else { &inputs },
        out,
        matches!(delta.target.content, super::CookContent::Playable { .. }),
        None,
    )?;
    let frozen = verify_manifest(base)
        .map_err(|e| e.join("\n"))?
        .ok_or("缺少基包 cook.json")?;
    let known = sources(delta_dir, &frozen, &delta)?;
    let staging = target.staging()?;
    let package = staging.package();
    fs::create_dir(&package).map_err(|e| format!("创建增量还原目录失败：{e}"))?;
    for file in &delta.target.files {
        let bytes = if let Some(old) = known.get(file.hash.as_str()) {
            // 基包在校验之后仍可能换版。复核实际复制的字节，不能只信上一步的文件表。
            let bytes = old.read_verified(base)?;
            if old.size != file.size {
                return Err(format!("增量文件长度与基包冲突：{}", file.path));
            }
            bytes
        } else {
            read_blob(delta_dir, file)?
        };
        write_file(&package.join(&file.path), &bytes)?;
    }
    finish_package(&staging, &delta.target)?;
    let warning = target.release(&staging, in_place.then_some(delta.base.as_str()))?;
    Ok((delta.target, warning))
}
