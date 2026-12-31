//! 只展开实际选中材质引用的着色器。材质、原文和 GUID 登记全部固定本次读取的字节。
use super::{source_catalog, CookRuntime, SelectedSources, SurfaceValidator};
use crate::{AssetPaths, MaterialAsset, MetaFile, SearchPaths};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(super) fn collect(
    root: &Path,
    runtime: &CookRuntime,
    sources: &BTreeMap<String, PathBuf>,
    files: &mut SelectedSources,
    check: Option<SurfaceValidator>,
) -> Result<(), String> {
    let mut bindings = BTreeMap::new();
    for (path, pinned) in files.iter_mut() {
        if !Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mat"))
        {
            continue;
        }
        let bytes = std::fs::read(&sources[path]).map_err(|e| format!("{path}：{e}"))?;
        let text = std::str::from_utf8(&bytes).map_err(|e| format!("{path}：{e}"))?;
        let asset = MaterialAsset::from_ron(text).map_err(|e| format!("{path}：{e}"))?;
        if let Some(shader) = asset.shader {
            bindings.insert(shader.source, path.clone());
        }
        *pinned = Some(bytes);
    }
    if bindings.is_empty() {
        return Ok(());
    }
    let paths = AssetPaths::new(root, SearchPaths::default(), Some(source_catalog(sources)))
        .with_shader_root(runtime.shaders.as_deref());
    let mut modules = Vec::new();
    let mut names = BTreeSet::new();
    for (reference, material) in bindings {
        let (path, text) = paths
            .read_surface(&reference)
            .map_err(|err| format!("{material} → {reference}：{err}"))?;
        if !sources.contains_key(&path) || !names.insert(path.to_lowercase()) {
            return Err(format!("{material} 引用重复或未收录的着色器 {path}"));
        }
        let meta = format!("{path}.meta");
        let file = sources.get(&meta).ok_or_else(|| format!("缺少 {meta}"))?;
        let bytes = std::fs::read(file).map_err(|err| format!("{meta}：{err}"))?;
        let identity: MetaFile =
            ron::de::from_bytes(&bytes).map_err(|err| format!("{meta}：{err}"))?;
        if Some(identity.guid.as_str()) != reference.strip_prefix("guid://") {
            return Err(format!("发布期间着色器身份变化：{meta}"));
        }
        files.insert(meta, Some(bytes));
        modules.push((path, text));
    }
    check.ok_or("项目材质需要渲染器验证着色器")?(&modules)?;
    for (path, text) in modules {
        files.insert(path, Some(text.into_bytes()));
    }
    Ok(())
}
