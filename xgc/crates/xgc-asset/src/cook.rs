//! 资产烹饪：复制运行时资产，组包并发布已自检的关卡目录。

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use xgc_base::path::{is_prefab_path, normalize_project_relative};
use xgc_base::scene_catalog::SceneFile;

use crate::{catalog_from_metas, find_files_in, is_meta_path, AssetCatalog};

use self::manifest::{
    file_entry, fnv_hex, validate_asset_path, validate_paths, write_manifest, MANIFEST,
};
use self::publish::Staging;

mod manifest;
mod publish;

pub use manifest::{
    cooked_world_path, verify_manifest, CookContent, CookManifest, CookRuntime, CookedFile,
};
pub use publish::PackTarget;

const EXTENSIONS: &[&str] = &[
    "glb", "gltf", "bin", "wav", "lua", "png", "ppm", "ron", "meta", "ttf", "mat",
];

/// 复制资产并返回按路径排序的 manifest，完整回读后再替换上一次输出。
pub fn cook_project(root: &Path, out: &Path) -> Result<CookManifest, String> {
    cook_project_filtered(root, out, None)
}

/// `keep = None` 复制全部支持的源；`Some` 时从指定项目相对路径展开依赖。
pub fn cook_project_filtered(
    root: &Path,
    out: &Path,
    keep: Option<&BTreeSet<String>>,
) -> Result<CookManifest, String> {
    cook_project_with_runtime(root, out, CookRuntime::standalone(root), keep)
}

pub fn cook_project_with_runtime(
    root: &Path,
    out: &Path,
    runtime: CookRuntime,
    keep: Option<&BTreeSet<String>>,
) -> Result<CookManifest, String> {
    cook_project_with_selection(root, out, runtime, |_, sources| {
        dependency_closure(sources, DependencyRoots::Assets(keep), |_| Ok(None))
    })
}

/// 依赖列表必须对应同次读取的字节，复制时沿用这份内容。
pub struct PrefabDependencies {
    pub bytes: Vec<u8>,
    pub paths: BTreeSet<String>,
}

/// 烹饪全部支持的源，调用方负责解码预制体和报告读取错误。
pub fn cook_project_with_prefab_dependencies(
    root: &Path,
    out: &Path,
    runtime: CookRuntime,
    mut read_prefab: impl FnMut(&Path, &AssetCatalog, &Path) -> Result<PrefabDependencies, String>,
) -> Result<CookManifest, String> {
    cook_project_with_selection(root, out, runtime, |source, sources| {
        let catalog = source_catalog(sources);
        dependency_closure(sources, DependencyRoots::Assets(None), |path| {
            read_prefab(source, &catalog, path).map(Some)
        })
    })
}

fn cook_project_with_selection(
    root: &Path,
    out: &Path,
    runtime: CookRuntime,
    select: impl FnOnce(&Path, &BTreeMap<String, PathBuf>) -> Result<SelectedSources, String>,
) -> Result<CookManifest, String> {
    let runtime = runtime.normalized()?;
    if !root.is_dir() {
        return Err(format!("项目根不是目录：{}", root.display()));
    }
    let target = PackTarget::prepare_assets(root, out)?;
    let files = select_sources(&target.source, &target.output, &runtime, |sources| {
        select(&target.source, sources)
    })?;
    if let Some(manifest) =
        target.reuse_verified(|manifest| assets_unchanged(manifest, &runtime, &files))?
    {
        return Ok(manifest);
    }
    let staging = target.staging()?;
    let mut manifest = CookManifest::new(CookContent::Assets {}, runtime, files.len());
    write_assets(&staging.package(), &files, &mut manifest)?;
    if let Some(warning) = release_package(&target, &staging, &mut manifest)? {
        eprintln!("cook: {warning}");
    }
    Ok(manifest)
}

/// 场景写入已验证的 XGCB，插件复制调用方从核验句柄取得的原文。
/// 完整组包并回读成功后才替换正式目录，发布路径不装载 DLL。
pub fn pack_project(
    target: &PackTarget,
    runtime: CookRuntime,
    content: CookContent,
    native_files: BTreeMap<String, Vec<u8>>,
    world_dependencies: impl FnOnce(&Path, &AssetCatalog) -> Result<BTreeSet<String>, String>,
    mut read_prefab: impl FnMut(&Path, &AssetCatalog, &Path) -> Result<PrefabDependencies, String>,
    mut write_world: impl FnMut(&SceneFile, &Path) -> Result<(), String>,
) -> Result<(CookManifest, Option<String>), String> {
    let CookContent::Playable { native_plugins, .. } = &content else {
        return Err("组包需要可运行的场景目录".into());
    };
    let runtime = runtime.normalized()?;
    content.validate()?;
    let declared: BTreeSet<_> = native_plugins
        .iter()
        .flat_map(|plugin| plugin.paths())
        .collect();
    if !declared
        .into_iter()
        .eq(native_files.keys().map(String::as_str))
    {
        return Err("插件原文与 cook.json 的 native_plugins 登记不一致".into());
    }
    let source_root = &target.source;
    if !source_root.is_dir() {
        return Err(format!("项目根不是目录：{}", source_root.display()));
    }
    let files = select_sources(source_root, &target.output, &runtime, |sources| {
        let catalog = source_catalog(sources);
        let keep = world_dependencies(source_root, &catalog)?;
        dependency_closure(sources, DependencyRoots::Required(&keep), |path| {
            read_prefab(source_root, &catalog, path).map(Some)
        })
    })?;
    validate_paths(
        files
            .iter()
            .map(|file| file.relative.as_str())
            .chain(native_files.keys().map(String::as_str)),
    )?;
    let staging = target.staging()?;
    let package = staging.package();
    let mut manifest = CookManifest::new(content, runtime, files.len() + native_files.len());
    write_assets(&package, &files, &mut manifest)?;
    for (relative, bytes) in native_files {
        write_asset(&package, &relative, &bytes, &mut manifest)?;
    }
    let CookContent::Playable { scene_catalog, .. } = &manifest.content else {
        unreachable!("组包始终使用可运行的场景目录");
    };
    for scene in &scene_catalog.files {
        let path = package.join(&scene.world);
        let parent = path.parent().expect("场景世界路径已校验");
        fs::create_dir_all(parent).map_err(|err| format!("创建场景目录失败：{err}"))?;
        write_world(scene, &path)?;
        manifest.files.push(file_entry(&package, &scene.world)?);
    }
    let warning = release_package(target, &staging, &mut manifest)?;
    Ok((manifest, warning))
}

fn release_package(
    target: &PackTarget,
    staging: &Staging,
    manifest: &mut CookManifest,
) -> Result<Option<String>, String> {
    let package = staging.package();
    manifest.files.sort_by(|a, b| a.path.cmp(&b.path));
    write_manifest(&package, manifest)?;
    let readback = verify_manifest(&package).map_err(|errors| errors.join("\n"))?;
    if readback.as_ref() != Some(&*manifest) {
        return Err("回读的 cook.json 与暂存清单不同".into());
    }
    target.release(staging)
}

// 已解析依赖的源保留原文，使复制的内容与查出的依赖相符。
type SelectedSources = BTreeMap<String, Option<Vec<u8>>>;

struct SourceFile {
    relative: String,
    source: PathBuf,
    pinned_bytes: Option<Vec<u8>>,
}

impl SourceFile {
    fn read(&self) -> Result<Cow<'_, [u8]>, String> {
        if let Some(bytes) = &self.pinned_bytes {
            return Ok(Cow::Borrowed(bytes));
        }
        fs::read(&self.source)
            .map(Cow::Owned)
            .map_err(|err| format!("读取 {} 失败：{err}", self.source.display()))
    }
}

fn select_sources(
    source_root: &Path,
    published: &Path,
    runtime: &CookRuntime,
    select: impl FnOnce(&BTreeMap<String, PathBuf>) -> Result<SelectedSources, String>,
) -> Result<Vec<SourceFile>, String> {
    let mut sources = collect_sources(source_root, published)?;
    let mut files = select(&sources)?;
    if let Some(input) = &runtime.input {
        if !sources.contains_key(input) {
            return Err(format!("缺少项目输入映射：{input}"));
        }
        files.entry(input.clone()).or_default();
        let meta = format!("{input}.meta");
        if sources.contains_key(&meta) {
            files.entry(meta).or_default();
        }
    }
    validate_paths(files.keys().map(String::as_str))?;
    files
        .into_iter()
        .map(|(relative, pinned_bytes)| {
            validate_asset_path(&relative)?;
            let source = sources.remove(&relative).expect("所选资产来自源文件表");
            Ok(SourceFile {
                relative,
                source,
                pinned_bytes,
            })
        })
        .collect()
}

fn assets_unchanged(
    manifest: &CookManifest,
    runtime: &CookRuntime,
    files: &[SourceFile],
) -> Result<bool, String> {
    if &manifest.runtime != runtime || manifest.files.len() != files.len() {
        return Ok(false);
    }
    for (file, expected) in files.iter().zip(&manifest.files) {
        if file.relative != expected.path {
            return Ok(false);
        }
        let bytes = file.read()?;
        if bytes.len() as u64 != expected.size || fnv_hex(&bytes) != expected.hash {
            return Ok(false);
        }
    }
    Ok(true)
}

fn write_assets(
    out: &Path,
    files: &[SourceFile],
    manifest: &mut CookManifest,
) -> Result<(), String> {
    fs::create_dir(out).map_err(|err| format!("创建组包目录失败：{err}"))?;
    for file in files {
        write_asset(out, &file.relative, &file.read()?, manifest)?;
    }
    Ok(())
}

fn write_asset(
    out: &Path,
    relative: &str,
    bytes: &[u8],
    manifest: &mut CookManifest,
) -> Result<(), String> {
    let destination = out.join(relative);
    let parent = destination.parent().expect("资产路径已校验");
    fs::create_dir_all(parent).map_err(|err| format!("创建目录失败：{err}"))?;
    fs::write(&destination, bytes)
        .map_err(|err| format!("写入 {} 失败：{err}", destination.display()))?;
    manifest.files.push(CookedFile {
        path: relative.into(),
        size: bytes.len() as u64,
        hash: fnv_hex(bytes),
    });
    Ok(())
}

fn collect_sources(root: &Path, out: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let paths = find_files_in(
        root,
        |directory| {
            !publish::within(directory, out)
                && !publish::internal_directory(directory)
                && !matches!(
                    directory.file_name().and_then(|name| name.to_str()),
                    Some(".git" | "target" | ".autosave" | "dist")
                )
        },
        |_| true,
    )
    .map_err(|err| format!("读取 {} 失败：{err}", root.display()))?;
    Ok(paths
        .into_iter()
        .filter_map(|path| {
            let relative = path.strip_prefix(root).ok()?.to_str()?;
            let key = normalize_project_relative(relative).ok()?;
            // 清单和旧版输出的顶层世界镜像不能被外链重新解释为源资产。
            if [MANIFEST, "world.json", "world.xgcb"]
                .iter()
                .any(|name| key.eq_ignore_ascii_case(name))
            {
                return None;
            }
            Some((key, path))
        })
        .collect())
}

fn source_catalog(sources: &BTreeMap<String, PathBuf>) -> AssetCatalog {
    let mut metas: Vec<_> = sources
        .values()
        .map(PathBuf::as_path)
        .filter(|path| is_meta_path(path))
        .collect();
    // 重复 GUID 沿用资产目录的路径首占规则。
    metas.sort_unstable();
    catalog_from_metas(metas)
}

fn is_source_asset(path: &str) -> bool {
    is_prefab_path(Path::new(path))
        || Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

enum DependencyRoots<'a> {
    Assets(Option<&'a BTreeSet<String>>),
    Required(&'a BTreeSet<String>),
}

fn dependency_closure(
    sources: &BTreeMap<String, PathBuf>,
    roots: DependencyRoots<'_>,
    mut read_prefab: impl FnMut(&Path) -> Result<Option<PrefabDependencies>, String>,
) -> Result<SelectedSources, String> {
    let (mut pending, required): (Vec<String>, _) = match roots {
        DependencyRoots::Assets(keep) => (
            sources
                .keys()
                .filter(|path| {
                    is_source_asset(path) && keep.is_none_or(|keep| keep.contains(*path))
                })
                .cloned()
                .collect(),
            false,
        ),
        // 可运行包必须包含已解析到的依赖。资产烹饪的扩展名筛选和目录裁剪不能悄悄丢掉它们。
        DependencyRoots::Required(keep) => (keep.iter().cloned().collect(), true),
    };
    let mut files = SelectedSources::new();
    while let Some(path) = pending.pop() {
        let Some(source) = sources.get(&path) else {
            if required {
                return Err(format!("运行依赖未收录在组包源文件中：{path}"));
            }
            continue;
        };
        if files.contains_key(&path) {
            continue;
        }
        let meta = format!("{path}.meta");
        if sources.contains_key(&meta) {
            files.entry(meta).or_default();
        }
        let bytes = if is_prefab_path(source) {
            read_prefab(source)?.map(|prefab| {
                pending.extend(
                    prefab
                        .paths
                        .into_iter()
                        .filter(|path| required || is_source_asset(path)),
                );
                prefab.bytes
            })
        } else if source
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("gltf"))
        {
            match fs::read(source) {
                Ok(bytes) => {
                    pending.extend(gltf_dependencies(&path, &bytes, required)?);
                    Some(bytes)
                }
                Err(err) if required => return Err(format!("读取 {path} 失败：{err}")),
                Err(_) => None,
            }
        } else {
            None
        };
        files.insert(path, bytes);
    }
    Ok(files)
}

#[derive(Deserialize)]
struct GltfDependencies {
    #[serde(default)]
    buffers: Vec<GltfResource>,
    #[serde(default)]
    images: Vec<GltfResource>,
}

#[derive(Deserialize)]
struct GltfResource {
    uri: Option<String>,
}

fn gltf_dependencies(model: &str, bytes: &[u8], required: bool) -> Result<Vec<String>, String> {
    let document: GltfDependencies = match serde_json::from_slice(bytes) {
        Ok(document) => document,
        Err(err) if required => return Err(format!("解析 {model} 的外链失败：{err}")),
        Err(_) => return Ok(Vec::new()),
    };
    let mut paths = Vec::new();
    for uri in document
        .buffers
        .into_iter()
        .chain(document.images)
        .filter_map(|resource| resource.uri)
        .filter(|uri| !uri.starts_with("data:"))
    {
        match external_path(model, &uri) {
            Some(path) => paths.push(path),
            None if required => return Err(format!("{model}：外链不是项目内的文件路径 {uri}")),
            None => {}
        }
    }
    Ok(paths)
}

fn external_path(model: &str, uri: &str) -> Option<String> {
    let uri = uri.strip_prefix("file://").unwrap_or(uri);
    if uri.starts_with(['/', '\\']) || uri.contains(':') {
        return None;
    }
    let mut parts: Vec<_> = model.split('/').collect();
    parts.pop();
    // 外链相对模型目录；允许同项目的兄弟目录，不能越过项目根。
    for part in uri.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}
