//! 早期原生清单、登记世界与预制体的一次性离线升级。正常读取只接受当前格式。
//!
//! 原生 v1/v2 的场景列表只提供世界路径，直接升级沿用这些路径和登记顺序。
//! 如需旧 RON 场景路径及独立构建顺序，应重新迁移原 RON 项目。

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::Deserialize;
use xgc_asset::{find_files, is_meta_path};
use xgc_migrate::{PluginMigration, ProjectCheckReport};
use xgc_store::project::has_pending_prefab_apply;
use xgc_store::{
    is_prefab_path, load_world, save_project, save_world, ProjectManifest, ProjectSession,
    StoreError, PROJECT_FORMAT_VERSION,
};

use crate::check_cmd::project::check_session_with_documents;

mod documents;
mod manifest;
mod prefabs;
#[cfg(test)]
mod tests;
use documents::{world_imports, WorldImport};
use manifest::read_manifest_for_upgrade;
use prefabs::{prefab_imports, PrefabImport};

const MANIFEST: &str = "project.xgc";
const PROJECT_LOCK: &str = ".xgc-project.lock";

#[derive(Deserialize)]
struct FormatVersion {
    format_version: u32,
}

#[derive(Debug)]
enum UpgradeError {
    Invalid(String),
    Failed(String),
    Problems(Vec<String>),
}

pub(crate) fn upgrade(
    root: &Path,
    output: &Path,
    dry_run: bool,
    plugins: Option<&PluginMigration>,
) -> ExitCode {
    let (report, next_entity_id) = match upgrade_project(root, output, dry_run, plugins) {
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
    eprintln!("仅转换已登记的场景和预制体；独立快照、日志及烹饪世界若存在，仅原样复制。");
    ExitCode::SUCCESS
}

fn upgrade_project(
    root: &Path,
    output: &Path,
    dry_run: bool,
    plugins: Option<&PluginMigration>,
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
    // 把链接拒绝在读取引用前，避免在源与目标之间改变链接的相对含义。
    let entries = project_entries(&root)?;
    let project = ProjectSession::from_manifest(&manifest_path, candidate.clone())
        .map_err(|err| UpgradeError::Invalid(err.to_string()))?;
    let bundle = external_bundle(&root, &candidate, plugins)?;
    if let Some(bundle) = bundle {
        candidate.native_plugins = bundle.declarations().to_vec();
        candidate
            .validate()
            .map_err(|err| UpgradeError::Invalid(err.to_string()))?;
    }
    let upgrade_manifest = source_version != PROJECT_FORMAT_VERSION || bundle.is_some();
    let registry = bundle
        .map(PluginMigration::components)
        .unwrap_or_else(|| project.project_components())
        .registry();
    // 在解析 GUID 之前记录侧车原文。整理出的世界和预制体都来自同批源原文。
    let metas = meta_files(&root, &entries)?;
    let worlds = world_imports(&root, &project, plugins)?;
    let prefabs = prefab_imports(&root, &entries, registry, plugins)?;
    if !upgrade_manifest
        && worlds.values().all(|world| !world.rewrite)
        && prefabs.values().all(|prefab| prefab.replacement.is_none())
    {
        return Err(UpgradeError::Invalid(
            "项目没有需要升级的清单、登记场景或预制体".into(),
        ));
    }
    let audit = check_session_with_documents(
        &project,
        registry,
        prefabs.keys().cloned(),
        |path| {
            worlds
                .get(path)
                .map(|world| world.world.clone())
                .ok_or_else(|| missing_document(path))
        },
        |path| {
            prefabs
                .get(path)
                .map(|prefab| prefab.output_bytes().to_vec())
                .ok_or_else(|| missing_document(path))
        },
    )
    .map_err(UpgradeError::Failed)?;
    require_clean(&audit.report)?;
    if source_version == 1 {
        candidate.next_entity_id = audit.next_entity_id;
    }
    let plan = UpgradePlan {
        entries,
        worlds,
        prefabs,
        metas,
        manifest: upgrade_manifest.then_some(&candidate),
        original_manifest: &original,
        source_project: &project,
        bundle,
    };
    if dry_run {
        check_upgrade_source(&root, &plan)?;
    } else {
        publish(&root, &output, &plan)?;
    }
    Ok((audit.report, candidate.next_entity_id))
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

fn missing_document(path: &Path) -> StoreError {
    StoreError::Format(format!("{} 不在本次离线复制清单中", path.display()))
}

fn external_bundle<'a>(
    root: &Path,
    source: &ProjectManifest,
    plugins: Option<&'a PluginMigration>,
) -> Result<Option<&'a PluginMigration>, UpgradeError> {
    let Some(plugins) = plugins else {
        return Ok(None);
    };
    if !source.native_plugins.is_empty() {
        if source.native_plugins.as_slice() != plugins.declarations() {
            return Err(UpgradeError::Invalid(
                "--plugin-map 中的插件声明与源项目已有的 native_plugins 不完全相同".into(),
            ));
        }
        // 清单相同时已有的项目文件就是交付物，外部映射只负责转换数据。
        return Ok(None);
    }
    check_bundle_destinations(root, plugins)?;
    Ok(Some(plugins))
}

fn check_bundle_destinations(root: &Path, bundle: &PluginMigration) -> Result<(), UpgradeError> {
    for artifact in bundle.artifact_paths() {
        let relative = Path::new(artifact);
        for (index, path) in relative.ancestors().enumerate() {
            let Some(name) = path.file_name() else {
                break;
            };
            let target = root.join(path);
            let conflicts = if path == Path::new(name) && is_generated_root_file(name) {
                true
            } else {
                match fs::symlink_metadata(&target) {
                    Ok(meta) => index == 0 || !meta.is_dir() || is_indirection(&meta),
                    Err(err) if err.kind() == ErrorKind::NotFound => false,
                    // 先继续检查更短的祖先，让普通文件给出明确的路径冲突。
                    Err(err) if err.kind() == ErrorKind::NotADirectory => false,
                    Err(err) => return Err(io_error(&target, err)),
                }
            };
            if conflicts {
                return Err(UpgradeError::Invalid(format!(
                    "原生插件产物 {artifact} 与项目路径 {} 冲突，不能覆盖",
                    path.display()
                )));
            }
        }
    }
    Ok(())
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
    canonical_source_entry(root, path).map(|(meta, _)| meta)
}

fn canonical_source_entry(root: &Path, path: &Path) -> Result<(Metadata, PathBuf), UpgradeError> {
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
    Ok((meta, canonical))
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
    worlds: BTreeMap<PathBuf, WorldImport>,
    prefabs: BTreeMap<PathBuf, PrefabImport>,
    metas: BTreeMap<PathBuf, Vec<u8>>,
    manifest: Option<&'a ProjectManifest>,
    original_manifest: &'a [u8],
    source_project: &'a ProjectSession,
    bundle: Option<&'a PluginMigration>,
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
        let (meta, canonical) = canonical_source_entry(root, &source)?;
        if meta.is_dir() != entry.directory {
            return Err(UpgradeError::Invalid(format!(
                "源路径已变更：{}",
                source.display()
            )));
        }
        if entry.directory {
            fs::create_dir(&target).map_err(|err| io_error(&target, err))?;
        } else if let Some(world) = plan.worlds.get(&canonical) {
            if world.rewrite {
                save_world(&target, &world.world)
                    .map_err(|err| UpgradeError::Failed(format!("{}：{err}", target.display())))?;
            } else {
                fs::write(&target, &world.original).map_err(|err| io_error(&target, err))?;
            }
        } else if is_prefab_path(&entry.relative) {
            let prefab = plan
                .prefabs
                .get(&canonical)
                .ok_or_else(|| source_changed(&source))?;
            fs::write(&target, prefab.output_bytes()).map_err(|err| io_error(&target, err))?;
            prefab_paths.push(target);
        } else if let Some(bytes) = plan.metas.get(&entry.relative) {
            fs::write(&target, bytes).map_err(|err| io_error(&target, err))?;
        } else {
            fs::copy(&source, &target).map_err(|err| io_error(&source, err))?;
        }
    }
    if let Some(bundle) = plan.bundle {
        bundle
            .write_artifacts(staging)
            .map_err(UpgradeError::Failed)?;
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
    let audit = check_session_with_documents(
        &project,
        project.project_components().registry(),
        prefab_paths,
        load_world,
        |path| Ok(fs::read(path)?),
    )
    .map_err(UpgradeError::Failed)?;
    require_clean(&audit.report)
}

fn check_upgrade_source(root: &Path, plan: &UpgradePlan<'_>) -> Result<(), UpgradeError> {
    require_no_pending_apply(root)?;
    source_is_unchanged(root, &root.join(MANIFEST), plan.original_manifest)?;
    if !plan.source_project.manifest().native_plugins.is_empty() {
        plan.source_project
            .ensure_native_plugins_unchanged()
            .map_err(|err| UpgradeError::Invalid(err.to_string()))?;
    }
    for (path, world) in &plan.worlds {
        source_is_unchanged(root, path, &world.original)?;
    }
    for (path, prefab) in &plan.prefabs {
        source_is_unchanged(root, path, &prefab.original)?;
    }
    for (relative, bytes) in &plan.metas {
        source_is_unchanged(root, &root.join(relative), bytes)?;
    }
    // 文件数未变不代表 GUID 查找和体检对象未变，还要核对捕获的路径集合。
    let mut meta_count = 0;
    let mut prefab_count = 0;
    let documents = find_files(root, |path| is_meta_path(path) || is_prefab_path(path))
        .map_err(|err| io_error(root, err))?;
    for path in documents {
        if is_meta_path(&path) {
            let relative = path.strip_prefix(root).map_err(|_| source_changed(&path))?;
            if !plan.metas.contains_key(relative) {
                return Err(source_changed(&path));
            }
            meta_count += 1;
        } else {
            if !plan.prefabs.contains_key(&path) {
                return Err(source_changed(&path));
            }
            prefab_count += 1;
        }
    }
    if meta_count != plan.metas.len() || prefab_count != plan.prefabs.len() {
        return Err(source_changed(root));
    }
    if let Some(bundle) = plan.bundle {
        check_bundle_destinations(root, bundle)?;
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
