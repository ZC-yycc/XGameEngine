//! 资产烹饪：复制运行时资产，组包并发布已自检的关卡目录。

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use xgc_base::path::{is_prefab_path, is_source_asset, normalize_project_relative};
use xgc_base::scene_catalog::SceneFile;

use crate::{
    catalog_from_metas, find_files_in, is_meta_path, resolve_read_path, AssetCatalog, SearchPaths,
};

use self::manifest::{validate_asset_path, validate_paths, MANIFEST};
use self::output::PackageWriter;

mod delta;
pub mod game;
mod manifest;
pub(crate) use manifest::checked_file;
mod output;
mod publish;
mod surfaces;
pub type SurfaceValidator = fn(&[(String, String)], &crate::MapCatalog) -> Result<(), String>;
pub mod publisher;

pub use delta::apply_delta;
pub use manifest::{
    cooked_world_path, verify_manifest, verify_manifest_with_file, CookContent, CookManifest,
    CookRuntime, CookedFile, VerifiedPackage,
};
pub use publish::{recover_package, PackTarget};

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
    let search = SearchPaths::new(&runtime.search_paths);
    cook_project_with_selection(root, out, None, runtime, None, |root, sources| {
        dependency_closure(
            root,
            sources,
            DependencyRoots::Assets(keep),
            &search,
            |_| Ok(None),
        )
    })
}

/// 依赖列表必须对应同次读取的字节，复制时沿用这份内容。
pub struct PrefabDependencies {
    pub next_entity_id: u64,
    pub bytes: Vec<u8>,
    pub paths: BTreeSet<String>,
}

/// 烹饪全部支持的源，调用方负责解码预制体和报告读取错误。
pub fn cook_project_with_prefab_dependencies(
    root: &Path,
    out: &Path,
    base_manifest: Option<&Path>,
    runtime: CookRuntime,
    validate_surfaces: SurfaceValidator,
    mut read_prefab: impl FnMut(&Path, &AssetCatalog, &Path) -> Result<PrefabDependencies, String>,
) -> Result<CookManifest, String> {
    let search = SearchPaths::new(&runtime.search_paths);
    cook_project_with_selection(
        root,
        out,
        base_manifest,
        runtime,
        Some(validate_surfaces),
        |root, sources| {
            let catalog = source_catalog(sources);
            dependency_closure(
                root,
                sources,
                DependencyRoots::Assets(None),
                &search,
                |path| read_prefab(root, &catalog, path).map(Some),
            )
        },
    )
}

fn cook_project_with_selection(
    root: &Path,
    out: &Path,
    base_manifest: Option<&Path>,
    runtime: CookRuntime,
    validate_surfaces: Option<SurfaceValidator>,
    select: impl FnOnce(&Path, &BTreeMap<String, PathBuf>) -> Result<SelectedSources, String>,
) -> Result<CookManifest, String> {
    let runtime = runtime.normalized()?;
    if !root.is_dir() {
        return Err(format!("项目根不是目录：{}", root.display()));
    }
    let target = PackTarget::prepare_assets(root, out, base_manifest)?;
    let files = select_sources(
        &target.source,
        &target.output,
        &runtime,
        validate_surfaces,
        |sources| select(&target.source, sources),
    )?;
    if let Some(manifest) =
        target.reuse_verified(|manifest| assets_unchanged(manifest, &runtime, &files))?
    {
        return Ok(manifest);
    }
    let mut writer = PackageWriter::new(&target)?;
    let mut manifest = CookManifest::new(CookContent::Assets {}, runtime, files.len());
    writer.assets(&files, &mut manifest)?;
    if let Some(warning) = writer.release(&mut manifest)? {
        eprintln!("cook: {warning}");
    }
    Ok(manifest)
}

/// 场景写入已验证的 XGCB，插件复制调用方从核验句柄取得的原文。
/// 完整组包并回读成功后才替换正式目录，发布路径不装载 DLL。
pub fn pack_project(
    target: &PackTarget,
    runtime: CookRuntime,
    mut content: CookContent,
    native_files: BTreeMap<String, Vec<u8>>,
    world_dependencies: impl FnOnce(
        &Path,
        &AssetCatalog,
        &mut Vec<CookedFile>,
    ) -> Result<BTreeSet<String>, String>,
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
    let search = SearchPaths::new(&runtime.search_paths);
    let mut verified_inputs = Vec::new();
    let files = select_sources(
        source_root,
        &target.output,
        &runtime,
        target.validate_surfaces,
        |sources| {
            let catalog = source_catalog(sources);
            let mut keep = world_dependencies(source_root, &catalog, &mut verified_inputs)?;
            keep.extend(verified_inputs.iter().map(|e| e.path.clone()));
            dependency_closure(
                source_root,
                sources,
                DependencyRoots::Required(&keep),
                &search,
                |path| {
                    let prefab = read_prefab(source_root, &catalog, path)?;
                    // 单世界打包没有 project.xgc，也要避开嵌套预制体已经发行的来源 ID。
                    if let CookContent::Playable { next_entity_id, .. } = &mut content {
                        *next_entity_id = (*next_entity_id).max(prefab.next_entity_id);
                    }
                    Ok(Some(prefab))
                },
            )
        },
    )?;
    validate_paths(
        files
            .iter()
            .map(|file| file.relative.as_str())
            .chain(native_files.keys().map(String::as_str)),
    )?;
    let mut writer = PackageWriter::new(target)?;
    let mut manifest = CookManifest::new(content, runtime, files.len() + native_files.len());
    writer.assets(&files, &mut manifest)?;
    // 分区文件可能远大于进程预算。只保存体检摘要，复制后和发布前核对同一份原文。
    if !verified_inputs.is_empty() {
        let actual: BTreeMap<_, _> = manifest.files.iter().map(|f| (&f.path, f)).collect();
        for entry in &verified_inputs {
            if actual.get(&entry.path).copied() != Some(entry) {
                return Err(format!("组包期间文件变化：{}", entry.path));
            }
        }
    }
    for (relative, bytes) in native_files {
        manifest.files.push(writer.asset(&relative, &bytes)?);
    }
    let CookContent::Playable { scene_catalog, .. } = &manifest.content else {
        unreachable!("组包始终使用可运行的场景目录");
    };
    for scene in &scene_catalog.files {
        manifest.files.push(writer.world(scene, &mut write_world)?);
    }
    let warning = writer.release(&mut manifest)?;
    Ok((manifest, warning))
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
    validate_surfaces: Option<SurfaceValidator>,
    select: impl FnOnce(&BTreeMap<String, PathBuf>) -> Result<SelectedSources, String>,
) -> Result<Vec<SourceFile>, String> {
    let mut sources = collect_sources(source_root, published)?;
    let mut files = select(&sources)?;
    surfaces::collect(
        source_root,
        runtime,
        &sources,
        &mut files,
        validate_surfaces,
    )?;
    // 脚本可在运行时拼接词条。整本词典进入依赖闭包，写入的字节就是通过检查的原文。
    let catalog = crate::localization::CATALOG;
    if let Some(path) = sources.get(catalog) {
        let bytes = fs::read(path).map_err(|err| format!("{catalog}：{err}"))?;
        crate::localization::TextCatalog::parse(&bytes)?;
        files.insert(catalog.into(), Some(bytes));
    }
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
        if !expected.matches_bytes(&file.read()?) {
            return Ok(false);
        }
    }
    Ok(true)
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
            // 清单和顶层世界镜像属于构建保留文件名，禁止外链将其解释为源资产。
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

enum DependencyRoots<'a> {
    Assets(Option<&'a BTreeSet<String>>),
    Required(&'a BTreeSet<String>),
}

fn dependency_closure(
    root: &Path,
    sources: &BTreeMap<String, PathBuf>,
    roots: DependencyRoots<'_>,
    search: &SearchPaths,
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
        } else if is_script_path(source) {
            // 运行时脚本可以按字符串路径加载音频 / 材质 / UI 图片 / 预制体；
            // 这些引用不在组件字段里，只能读出脚本字面量再按同一读取入口校验。
            let dependencies =
                script_asset_dependencies(root, &path, source, sources, search, required)?;
            pending.extend(
                dependencies
                    .into_iter()
                    .filter(|path| required || is_source_asset(path)),
            );
            None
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

/// 与打包共用外链路径折叠和越界检查。调用方按项目读取规则检查文件是否可用。
pub fn gltf_external_paths(model: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    gltf_dependencies(model, bytes, true)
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

pub fn external_path(model: &str, uri: &str) -> Option<String> {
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

/// 脚本字符串能加载的资产扩展名。这里只列运行时真的会按字符串路径读盘的类型，
/// 不认函数名：`ui_set_image`、`set_material_asset`、`spawn_prefab` 与音频走同一条规则。
const SCRIPT_ASSET_EXTENSIONS: &[&str] = &["wav", "mat", "png", "ppm"];

fn is_script_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("lua"))
}

fn is_script_asset_reference(relative: &str) -> bool {
    is_prefab_path(Path::new(relative))
        || Path::new(relative)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                SCRIPT_ASSET_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
            })
}

/// 音频读取走 `AssetPaths::resolve`（带 `search_paths` 兜底）；材质、UI 图片与预制体
/// 走直达路径，与运行时各自入口的查找顺序一致。
fn script_reference_uses_search_paths(relative: &str) -> bool {
    Path::new(relative)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"))
}

/// 编辑器和打包共用同一套 Lua 字面量规则，只取可能指向资产的相对路径。
/// 不推断运行分支或动态拼接的路径，是否命中实际文件由调用方检查。
pub fn script_asset_references(text: &str) -> impl Iterator<Item = String> {
    lua_string_literals(text)
        .into_iter()
        .filter_map(|s| normalize_project_relative(s.trim()).ok())
        .filter(|path| is_script_asset_reference(path))
}

/// 收集一个脚本里按字符串引用的真实项目资产；缺失或非项目相对路径留给运行时按原语义报错。
fn script_asset_dependencies(
    root: &Path,
    script: &str,
    source: &Path,
    sources: &BTreeMap<String, PathBuf>,
    search: &SearchPaths,
    required: bool,
) -> Result<Vec<String>, String> {
    let text = match fs::read_to_string(source) {
        Ok(text) => text,
        Err(err) if required => return Err(format!("读取 {script} 失败：{err}")),
        Err(_) => return Ok(Vec::new()),
    };
    let mut paths = Vec::new();
    for relative in script_asset_references(&text) {
        let direct = SearchPaths::default();
        let search = if script_reference_uses_search_paths(&relative) {
            search
        } else {
            &direct
        };
        let Ok(resolved) = resolve_read_path(root, &relative, search, None) else {
            continue;
        };
        let Some(relative) = project_relative(root, &resolved) else {
            continue;
        };
        // 只收本次组包能复制到的真实源文件；缺失的引用留给运行时在读取入口按原语义报错。
        if sources.contains_key(&relative) && !paths.contains(&relative) {
            paths.push(relative);
        }
    }
    Ok(paths)
}

fn project_relative(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?.to_str()?;
    normalize_project_relative(relative).ok()
}

/// 提取 Lua 源码里的字符串字面量（短字符串与长括号字符串），跳过注释。
///
/// 只做词法扫描、不执行脚本：`--` 行注释、`--[=*[ … ]=*]` 长注释、单/双引号字符串
/// （含反斜杠转义）与 `[[…]]` 长字符串。注释里的路径不会被当成引用。
fn lua_string_literals(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut literals = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                i += 2;
                if let Some((level, content_start)) = long_bracket_open(bytes, i) {
                    let mut skipped = Vec::new();
                    i = read_long_bracket(bytes, content_start, level, &mut skipped);
                } else {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                }
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                let mut literal = Vec::new();
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\' {
                        i += 1;
                        if i < bytes.len() {
                            literal.push(bytes[i]);
                            i += 1;
                        }
                    } else {
                        literal.push(bytes[i]);
                        i += 1;
                    }
                }
                i = (i + 1).min(bytes.len());
                literals.push(String::from_utf8_lossy(&literal).into_owned());
            }
            b'[' => match long_bracket_open(bytes, i) {
                Some((level, content_start)) => {
                    let mut literal = Vec::new();
                    i = read_long_bracket(bytes, content_start, level, &mut literal);
                    literals.push(String::from_utf8_lossy(&literal).into_owned());
                }
                None => i += 1,
            },
            _ => i += 1,
        }
    }
    literals
}

/// 若 `bytes[i..]` 是 Lua 长括号开头 `[=*[`，返回（等号个数, 内容起点）。
fn long_bracket_open(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    let mut j = i + 1;
    while bytes.get(j) == Some(&b'=') {
        j += 1;
    }
    (bytes.get(j) == Some(&b'[')).then_some((j - i - 1, j + 1))
}

/// 从长括号内容起点读到 `]=*]` 之后；未闭合则读到文件尾。
fn read_long_bracket(bytes: &[u8], from: usize, level: usize, literal: &mut Vec<u8>) -> usize {
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b']' {
            let mut j = i + 1;
            let mut equals = 0;
            while equals < level && bytes.get(j) == Some(&b'=') {
                equals += 1;
                j += 1;
            }
            if equals == level && bytes.get(j) == Some(&b']') {
                return j + 1;
            }
        }
        literal.push(bytes[i]);
        i += 1;
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::lua_string_literals;

    #[test]
    fn lua_string_literals_skip_comments_and_keep_real_strings() {
        let source = r#"
-- "Resources/Audio/comment.wav"
--[[ "Resources/Audio/long-comment.wav" ]]
--[==[ "Resources/Audio/level-two-comment.wav" ]==]
local a = "Resources/Audio/bell.wav"
local b = 'Resources/Audio/tide.wav'
local c = "escaped \" quote and \\ backslash"
local d = [[Resources/Audio/long.wav]]
local e = [==[Resources/Materials/long.mat]==]
local f = "Harbor -- cast off"
function update(ctx) play_sound(ctx, "Resources/Audio/missing.wav", 1, 1) end
"#;
        assert_eq!(
            lua_string_literals(source),
            vec![
                "Resources/Audio/bell.wav",
                "Resources/Audio/tide.wav",
                "escaped \" quote and \\ backslash",
                "Resources/Audio/long.wav",
                "Resources/Materials/long.mat",
                "Harbor -- cast off",
                "Resources/Audio/missing.wav",
            ]
        );
    }
}
