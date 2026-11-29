//! 早期原生清单及预制体的一次性离线升级。项目的普通读取只接受当前格式。
//!
//! 原生 v1/v2 的场景列表只提供世界路径，直接升级沿用这些路径和登记顺序。
//! 如需旧 RON 场景路径及独立构建顺序，应重新迁移原 RON 项目。

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::{Deserialize, Deserializer};
use xgc_asset::{find_files, is_meta_path};
use xgc_base::layer::CollisionLayers;
use xgc_base::path::normalize_project_relative;
use xgc_base::render_settings::{RenderQuality, RenderSettings};
use xgc_base::scene_catalog::SceneCatalog;
use xgc_migrate::ProjectCheckReport;
use xgc_reflect::Registry;
use xgc_store::project::has_pending_prefab_apply;
use xgc_store::{
    decode_prefab, encode_prefab, is_prefab_path, save_project, PrefabDefinition, ProjectContent,
    ProjectManifest, ProjectSession, StoreError, PROJECT_FORMAT_VERSION,
};
use xgc_world::{EntityData, SceneEnvironment, WorldData};

use crate::check_cmd::project::check_session_with_prefab_bytes;

const MANIFEST: &str = "project.xgc";
const PROJECT_LOCK: &str = ".xgc-project.lock";
const IMPORT_PREFAB_VERSION: u32 = 6;

#[derive(Deserialize)]
struct FormatVersion {
    format_version: u32,
}

#[derive(Deserialize)]
struct ManifestImport {
    #[serde(default, deserialize_with = "read_watermark")]
    next_entity_id: Option<u64>,
    name: String,
    entry_scene: String,
    scenes: Vec<String>,
    content: ProjectContent,
    #[serde(default)]
    search_paths: Vec<String>,
    #[serde(default)]
    input: Option<String>,
    #[serde(default)]
    render: RenderSettings,
    #[serde(default)]
    quality: RenderQuality,
    #[serde(default)]
    layers: CollisionLayers,
}

fn read_watermark<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    // v2 写的是整数；只有省略字段才表示没有持久水位。
    u64::deserialize(deserializer).map(Some)
}

impl ManifestImport {
    fn into_candidate(self, source_version: u32) -> Result<ProjectManifest, UpgradeError> {
        let next_entity_id = if source_version == 1 {
            // v1 的审计需要从所有世界和预制体计算真实水位。
            u64::MAX
        } else {
            self.next_entity_id.ok_or_else(|| {
                UpgradeError::Failed("project.xgc 解析失败：缺少 next_entity_id".into())
            })?
        };
        let entry_scene = normalize_project_relative(&self.entry_scene).map_err(|defect| {
            UpgradeError::Invalid(format!(
                "project.xgc 的 entry_scene 不合法（{}）：{defect}",
                self.entry_scene
            ))
        })?;
        let mut scene_catalog = SceneCatalog::from_world_paths(entry_scene, self.scenes);
        scene_catalog.build_order = scene_catalog
            .files
            .iter()
            .map(|file| file.scene.clone())
            .collect();
        Ok(ProjectManifest {
            format_version: PROJECT_FORMAT_VERSION,
            next_entity_id,
            name: self.name,
            scene_catalog,
            content: self.content,
            search_paths: self.search_paths,
            input: self.input,
            render: self.render,
            quality: self.quality,
            layers: self.layers,
        })
    }
}

#[derive(Debug)]
enum UpgradeError {
    Invalid(String),
    Failed(String),
    Problems(Vec<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FlatPrefabImport {
    format_version: u32,
    kind: String,
    payload: FlatPrefabPayload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FlatPrefabPayload {
    revision: u64,
    next_id: u64,
    entities: Vec<EntityData>,
    #[serde(default)]
    environment: SceneEnvironment,
}

pub(crate) fn upgrade(root: &Path, output: &Path, dry_run: bool) -> ExitCode {
    let (report, next_entity_id) = match upgrade_project(root, output, dry_run) {
        Ok(result) => result,
        Err(UpgradeError::Invalid(err)) => {
            eprintln!("项目升级失败：{err}");
            return ExitCode::from(2);
        }
        Err(UpgradeError::Failed(err)) => {
            eprintln!("项目升级失败：{err}");
            return ExitCode::from(1);
        }
        Err(UpgradeError::Problems(problems)) => {
            eprintln!("项目体检未通过（{} 个问题），未开始升级：", problems.len());
            for problem in problems {
                eprintln!("  {problem}");
            }
            return ExitCode::from(2);
        }
    };
    let suffix = if dry_run {
        "（dry-run，未写盘）"
    } else {
        ""
    };
    println!(
        "migrate: project={} scenes={} prefabs={} next_entity_id={} -> {}{suffix}",
        report.name,
        report.scenes,
        report.prefabs,
        next_entity_id,
        output.display(),
    );
    ExitCode::SUCCESS
}

fn upgrade_project(
    root: &Path,
    output: &Path,
    dry_run: bool,
) -> Result<(ProjectCheckReport, u64), UpgradeError> {
    let root_meta = fs::symlink_metadata(root).map_err(|err| io_error(root, err))?;
    if !root_meta.is_dir() || is_indirection(&root_meta) {
        return Err(UpgradeError::Invalid("源项目必须是普通目录".into()));
    }
    let root = root.canonicalize().map_err(|err| io_error(root, err))?;
    let output = new_output(output)?;
    if output.starts_with(&root) || root.starts_with(&output) {
        return Err(UpgradeError::Invalid("源项目与输出目录不能重叠".into()));
    }

    require_no_pending_apply(&root)?;
    let manifest_path = root.join(MANIFEST);
    if !source_entry(&root, &manifest_path)?.is_file() {
        return Err(UpgradeError::Invalid("project.xgc 必须是普通文件".into()));
    }
    let original = fs::read(&manifest_path).map_err(|err| io_error(&manifest_path, err))?;
    let (mut candidate, source_version) = read_manifest_for_upgrade(&original)?;
    let upgrade_manifest = source_version != PROJECT_FORMAT_VERSION;
    let registry = xgc_world::builtin_registry();
    // 把链接拒绝在读取引用前，避免在源与目标之间改变链接的相对含义。
    let entries = project_entries(&root)?;
    let project = ProjectSession::from_manifest(&manifest_path, candidate.clone())
        .map_err(|err| UpgradeError::Invalid(err.to_string()))?;
    let prefabs = prefab_imports(&root, &entries)?;
    if !upgrade_manifest && prefabs.values().all(|prefab| prefab.replacement.is_none()) {
        return Err(UpgradeError::Invalid(
            "项目没有需要升级的清单或预制体".into(),
        ));
    }
    let metas = meta_files(&root, &entries)?;
    let audit =
        check_session_with_prefab_bytes(&project, &registry, prefabs.keys().cloned(), |path| {
            prefabs
                .get(path)
                .map(|prefab| prefab.output_bytes().to_vec())
                .ok_or_else(|| {
                    StoreError::Format(format!("预制体 {} 不在本次离线复制清单中", path.display()))
                })
        })
        .map_err(UpgradeError::Failed)?;
    require_clean(&audit.report)?;
    if source_version == 1 {
        candidate.next_entity_id = audit.next_entity_id;
    }
    let plan = UpgradePlan {
        entries,
        prefabs,
        metas,
        manifest: upgrade_manifest.then_some(&candidate),
        original_manifest: &original,
        registry: &registry,
    };
    if dry_run {
        check_upgrade_source(&root, &plan)?;
    } else {
        publish(&root, &output, &plan)?;
    }
    Ok((audit.report, candidate.next_entity_id))
}

fn read_manifest_for_upgrade(original: &[u8]) -> Result<(ProjectManifest, u32), UpgradeError> {
    fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, UpgradeError> {
        ron::de::from_bytes(bytes)
            .map_err(|err| UpgradeError::Failed(format!("project.xgc 解析失败：{err}")))
    }

    let source_version = parse::<FormatVersion>(original)?.format_version;
    let manifest = match source_version {
        1 | 2 => parse::<ManifestImport>(original)?.into_candidate(source_version)?,
        PROJECT_FORMAT_VERSION => parse(original)?,
        version => {
            return Err(UpgradeError::Invalid(format!(
                "原生项目离线升级不接受清单 v{version}"
            )))
        }
    };
    Ok((manifest, source_version))
}

fn require_no_pending_apply(root: &Path) -> Result<(), UpgradeError> {
    match has_pending_prefab_apply(root) {
        Ok(false) => Ok(()),
        Ok(true) => Err(UpgradeError::Invalid(format!(
            "{} 有未完成的预制体 Apply；请先用源项目的引擎恢复事务",
            root.display()
        ))),
        Err(StoreError::Io(err)) => Err(io_error(root, err)),
        Err(err) => Err(UpgradeError::Invalid(err.to_string())),
    }
}

struct PrefabImport {
    original: Vec<u8>,
    replacement: Option<Vec<u8>>,
}

impl PrefabImport {
    fn output_bytes(&self) -> &[u8] {
        self.replacement.as_deref().unwrap_or(&self.original)
    }
}

fn prefab_imports(
    root: &Path,
    entries: &[CopyEntry],
) -> Result<BTreeMap<PathBuf, PrefabImport>, UpgradeError> {
    let mut sources = BTreeMap::new();
    for entry in entries
        .iter()
        .filter(|entry| !entry.directory && is_prefab_path(&entry.relative))
    {
        let file = root.join(&entry.relative);
        if !source_entry(root, &file)?.is_file() {
            return Err(UpgradeError::Invalid(format!(
                "预制体已不再是普通文件：{}",
                entry.relative.display()
            )));
        }
        let file = file.canonicalize().map_err(|err| io_error(&file, err))?;
        let original = fs::read(&file).map_err(|err| io_error(&file, err))?;
        let replacement = import_prefab(&original).map_err(|err| {
            UpgradeError::Problems(vec![format!(
                "[prefab.parse] {}：{err}",
                entry.relative.display()
            )])
        })?;
        sources.insert(
            file,
            PrefabImport {
                original,
                replacement,
            },
        );
    }
    Ok(sources)
}

fn import_prefab(bytes: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
    let header: FormatVersion = serde_json::from_slice(bytes)?;
    if header.format_version != IMPORT_PREFAB_VERSION {
        decode_prefab(bytes)?;
        return Ok(None);
    }
    let FlatPrefabImport {
        format_version,
        kind,
        payload,
    } = serde_json::from_slice(bytes)?;
    if format_version != IMPORT_PREFAB_VERSION || kind != "prefab" {
        return Err(StoreError::Format(format!(
            "离线导入要求 v{IMPORT_PREFAB_VERSION} prefab，读到 v{format_version} {kind}"
        )));
    }
    let FlatPrefabPayload {
        revision,
        next_id,
        entities,
        environment,
    } = payload;
    let world = WorldData {
        revision,
        next_id,
        entities,
        environment,
    };
    encode_prefab(&PrefabDefinition::Flat { world }).map(Some)
}

fn require_clean(report: &ProjectCheckReport) -> Result<(), UpgradeError> {
    if report.has_problems() {
        return Err(UpgradeError::Problems(report.problems.clone()));
    }
    Ok(())
}

fn io_error(path: &Path, err: io::Error) -> UpgradeError {
    UpgradeError::Failed(format!("{}：{err}", path.display()))
}

fn output_exists(path: &Path) -> UpgradeError {
    UpgradeError::Invalid(format!("输出目录已存在：{}", path.display()))
}

fn require_missing(path: &Path) -> Result<(), UpgradeError> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io_error(path, err)),
        Ok(_) => Err(output_exists(path)),
    }
}

fn new_output(output: &Path) -> Result<PathBuf, UpgradeError> {
    require_missing(output)?;
    // 输出和中间目录都可能不存在。先解析最近的现有父目录，再拼回尚未创建的名字。
    let mut path = output;
    let mut missing = Vec::new();
    loop {
        match fs::metadata(path) {
            Ok(meta) if meta.is_dir() => break,
            Ok(_) => {
                return Err(UpgradeError::Invalid(format!(
                    "输出路径的上级不是目录：{}",
                    path.display()
                )));
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                let name = path.file_name().ok_or_else(|| {
                    UpgradeError::Invalid(format!("输出路径不合法：{}", output.display()))
                })?;
                missing.push(name);
                path = path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
            }
            Err(err) => return Err(io_error(path, err)),
        }
    }
    let mut absolute = path.canonicalize().map_err(|err| io_error(path, err))?;
    absolute.extend(missing.into_iter().rev());
    require_missing(&absolute)?;
    Ok(absolute)
}

fn is_indirection(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Windows junction 与部分 reparse point 不会被 is_symlink 识别。
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

fn source_entry(root: &Path, path: &Path) -> Result<Metadata, UpgradeError> {
    let meta = fs::symlink_metadata(path).map_err(|err| io_error(path, err))?;
    if is_indirection(&meta) || (!meta.is_file() && !meta.is_dir()) {
        return Err(UpgradeError::Invalid(format!(
            "源项目包含链接或特殊文件：{}",
            path.display()
        )));
    }
    let canonical = path.canonicalize().map_err(|err| io_error(path, err))?;
    if !canonical.starts_with(root) {
        return Err(UpgradeError::Invalid(format!(
            "源路径越出项目根目录：{}",
            path.display()
        )));
    }
    Ok(meta)
}

struct CopyEntry {
    relative: PathBuf,
    directory: bool,
}

fn is_generated_root_file(name: &OsStr) -> bool {
    [MANIFEST, PROJECT_LOCK].into_iter().any(|reserved| {
        let reserved = OsStr::new(reserved);
        if cfg!(windows) {
            name.eq_ignore_ascii_case(reserved)
        } else {
            name == reserved
        }
    })
}

fn project_entries(root: &Path) -> Result<Vec<CopyEntry>, UpgradeError> {
    let mut dirs = vec![PathBuf::new()];
    let mut entries = Vec::new();
    while let Some(dir) = dirs.pop() {
        let path = root.join(&dir);
        let listing = fs::read_dir(&path).map_err(|err| io_error(&path, err))?;
        for entry in listing {
            let entry = entry.map_err(|err| io_error(&path, err))?;
            let name = entry.file_name();
            if dir.as_os_str().is_empty() && is_generated_root_file(&name) {
                continue;
            }
            let relative = dir.join(name);
            let directory = source_entry(root, &entry.path())?.is_dir();
            if directory {
                dirs.push(relative.clone());
            }
            entries.push(CopyEntry {
                relative,
                directory,
            });
        }
    }
    entries.sort_unstable_by(|a, b| a.relative.cmp(&b.relative));
    Ok(entries)
}

fn meta_files(
    root: &Path,
    entries: &[CopyEntry],
) -> Result<BTreeMap<PathBuf, Vec<u8>>, UpgradeError> {
    entries
        .iter()
        .filter(|entry| !entry.directory && is_meta_path(&entry.relative))
        .map(|entry| {
            let source = root.join(&entry.relative);
            if !source_entry(root, &source)?.is_file() {
                return Err(source_changed(&source));
            }
            let bytes = fs::read(&source).map_err(|err| io_error(&source, err))?;
            Ok((entry.relative.clone(), bytes))
        })
        .collect()
}

struct UpgradePlan<'a> {
    entries: Vec<CopyEntry>,
    prefabs: BTreeMap<PathBuf, PrefabImport>,
    metas: BTreeMap<PathBuf, Vec<u8>>,
    manifest: Option<&'a ProjectManifest>,
    original_manifest: &'a [u8],
    registry: &'a Registry,
}

fn publish(root: &Path, output: &Path, plan: &UpgradePlan<'_>) -> Result<(), UpgradeError> {
    require_no_pending_apply(root)?;
    let parent = output
        .parent()
        .ok_or_else(|| UpgradeError::Invalid("输出必须是新的项目目录".into()))?;
    fs::create_dir_all(parent).map_err(|err| io_error(parent, err))?;
    require_missing(output)?;
    let name = output.file_name().unwrap_or_else(|| OsStr::new("project"));
    // 同一输出的升级进程独占同名暂存目录，取得目录之前没有清理它的权限。
    let mut staging_name = std::ffi::OsString::from(".");
    staging_name.push(name);
    staging_name.push(".xgc-upgrade-staging");
    let staging = parent.join(staging_name);
    fs::create_dir(&staging).map_err(|err| io_error(&staging, err))?;
    let result = prepare_staging(root, &staging, plan).and_then(|()| {
        check_upgrade_source(root, plan)?;
        require_missing(output)?;
        fs::rename(&staging, output).map_err(|err| io_error(output, err))
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn prepare_staging(
    root: &Path,
    staging: &Path,
    plan: &UpgradePlan<'_>,
) -> Result<(), UpgradeError> {
    let mut prefab_paths = Vec::new();
    for entry in &plan.entries {
        let source = root.join(&entry.relative);
        let target = staging.join(&entry.relative);
        if source_entry(root, &source)?.is_dir() != entry.directory {
            return Err(UpgradeError::Invalid(format!(
                "源路径已变更：{}",
                source.display()
            )));
        }
        if entry.directory {
            fs::create_dir(&target).map_err(|err| io_error(&target, err))?;
        } else if is_prefab_path(&entry.relative) {
            let path = source
                .canonicalize()
                .map_err(|err| io_error(&source, err))?;
            let prefab = plan
                .prefabs
                .get(&path)
                .ok_or_else(|| source_changed(&source))?;
            fs::write(&target, prefab.output_bytes()).map_err(|err| io_error(&target, err))?;
            prefab_paths.push(target);
        } else if let Some(bytes) = plan.metas.get(&entry.relative) {
            fs::write(&target, bytes).map_err(|err| io_error(&target, err))?;
        } else {
            fs::copy(&source, &target).map_err(|err| io_error(&source, err))?;
        }
    }
    // 源项目的日志可能在扫描期间出现；暂存目录绝不能尝试恢复源项目事务。
    require_no_pending_apply(staging)?;
    let manifest_path = staging.join(MANIFEST);
    if let Some(candidate) = plan.manifest {
        save_project(&manifest_path, candidate)
            .map_err(|err| UpgradeError::Failed(format!("{}：{err}", manifest_path.display())))?;
    } else {
        fs::write(&manifest_path, plan.original_manifest)
            .map_err(|err| io_error(&manifest_path, err))?;
    }
    // 回读实际发布的格式。目录外的预制体也可能有比场景更高的本地水位。
    let project = ProjectSession::open(&manifest_path)
        .map_err(|err| UpgradeError::Failed(err.to_string()))?;
    let audit = check_session_with_prefab_bytes(&project, plan.registry, prefab_paths, |path| {
        Ok(fs::read(path)?)
    })
    .map_err(UpgradeError::Failed)?;
    require_clean(&audit.report)
}

fn check_upgrade_source(root: &Path, plan: &UpgradePlan<'_>) -> Result<(), UpgradeError> {
    require_no_pending_apply(root)?;
    source_is_unchanged(root, &root.join(MANIFEST), plan.original_manifest)?;
    for (path, prefab) in &plan.prefabs {
        source_is_unchanged(root, path, &prefab.original)?;
    }
    // 新增侧车会改变 GUID 查找结果，即使已有侧车的原文都没有变。
    let meta_paths = find_files(root, is_meta_path).map_err(|err| io_error(root, err))?;
    if meta_paths.len() != plan.metas.len() {
        return Err(source_changed(root));
    }
    for (relative, bytes) in &plan.metas {
        source_is_unchanged(root, &root.join(relative), bytes)?;
    }
    require_no_pending_apply(root)
}

fn source_is_unchanged(root: &Path, path: &Path, original: &[u8]) -> Result<(), UpgradeError> {
    if !source_entry(root, path)?.is_file()
        || fs::read(path).map_err(|err| io_error(path, err))? != original
    {
        return Err(source_changed(path));
    }
    Ok(())
}

fn source_changed(path: &Path) -> UpgradeError {
    UpgradeError::Invalid(format!("源文件在升级期间发生变更：{}", path.display()))
}
