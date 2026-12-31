//! 按材质展开着色器和贴图，固定本次读取的字节与身份。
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
    let mut selected = Vec::new();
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
        if let Some(maps) = asset.maps {
            selected.push((path.clone(), maps));
        }
        *pinned = Some(bytes);
    }
    if bindings.is_empty() && selected.is_empty() {
        return Ok(());
    }
    let paths = AssetPaths::new(root, SearchPaths::default(), Some(source_catalog(sources)))
        .with_shader_root(runtime.shaders.as_deref());
    let mut modules = Vec::new();
    let mut names = BTreeSet::new();
    let mut maps = crate::MapCatalog::default();
    for (material, binding) in selected {
        maps.register(&paths, &binding)
            .map_err(|err| format!("{material}：{err}"))?;
    }
    let mut pin_identity = |reference: &str, path: &str| -> Result<(), String> {
        if !sources.contains_key(path) || !names.insert(path.to_lowercase()) {
            return Err(format!("材质引用重复或未收录的资源 {path}"));
        }
        let meta = format!("{path}.meta");
        let file = sources.get(&meta).ok_or_else(|| format!("缺少 {meta}"))?;
        let bytes = std::fs::read(file).map_err(|err| format!("{meta}：{err}"))?;
        let identity: MetaFile =
            ron::de::from_bytes(&bytes).map_err(|err| format!("{meta}：{err}"))?;
        if Some(identity.guid.as_str()) != reference.strip_prefix("guid://") {
            return Err(format!("发布期间资源身份变化：{meta}"));
        }
        files.insert(meta, Some(bytes));
        Ok(())
    };
    for (reference, material) in bindings {
        let (path, text) = paths
            .read_surface(&reference)
            .map_err(|err| format!("{material} → {reference}：{err}"))?;
        pin_identity(&reference, &path)?;
        modules.push((path, text));
    }
    let mut pinned = BTreeMap::new();
    for image in maps.layers().iter().flatten() {
        if let Some(old) = pinned.insert(&image.path, &image.bytes) {
            if old != &image.bytes {
                return Err(format!("发布期间贴图内容变化：{}", image.path));
            }
        } else {
            pin_identity(&image.reference, &image.path)?;
        }
    }
    check.ok_or("项目材质需要渲染器验证着色器与贴图")?(&modules, &maps)?;
    for (path, bytes) in pinned {
        files.insert(path.clone(), Some(bytes.to_vec()));
    }
    for (path, text) in modules {
        files.insert(path, Some(text.into_bytes()));
    }
    Ok(())
}
