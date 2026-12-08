//! 迁移计划里的文件清单。预检和发布使用同一批路径，避免干跑漏掉已存在的内容。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{self, Component, Path, PathBuf};

use super::documents::canonical;
use super::ProjectMigrationError;

pub(super) struct Copies {
    directories: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, PathBuf>,
}

impl Copies {
    pub(super) fn plan(
        root: &Path,
        directories: &[String],
        input: Option<&str>,
        excluded: &BTreeSet<PathBuf>,
    ) -> Result<Self, ProjectMigrationError> {
        let mut plan = Self {
            directories: BTreeSet::new(),
            files: BTreeMap::new(),
        };
        for dir in directories {
            if root.join(dir).is_dir() {
                plan.collect(root, Path::new(dir), excluded)?;
            }
        }
        if let Some(input) = input {
            let path = Path::new(input);
            plan.files.insert(path_key(path), path.to_path_buf());
        }
        Ok(plan)
    }

    fn collect(
        &mut self,
        root: &Path,
        dir: &Path,
        excluded: &BTreeSet<PathBuf>,
    ) -> Result<(), ProjectMigrationError> {
        if !self.directories.insert(dir.to_path_buf()) {
            return Ok(());
        }
        let absolute = root.join(dir);
        let io = |err: std::io::Error| ProjectMigrationError::Io {
            path: absolute.clone(),
            message: err.to_string(),
        };
        for entry in fs::read_dir(&absolute).map_err(io)? {
            let entry = entry.map_err(io)?;
            let child = dir.join(entry.file_name());
            let kind = entry.file_type().map_err(io)?;
            if kind.is_dir() {
                self.collect(root, &child, excluded)?;
            } else if kind.is_file() {
                let key = path_key(&child);
                if !excluded.contains(&key) {
                    self.files.entry(key).or_insert(child);
                }
            }
        }
        Ok(())
    }

    pub(super) fn validate<'a>(
        &self,
        outputs: impl IntoIterator<Item = &'a str>,
        reserved: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), ProjectMigrationError> {
        let mut occupied = BTreeMap::new();
        for target in outputs {
            if occupied
                .insert(path_key(Path::new(target)), target)
                .is_some()
            {
                return Err(ProjectMigrationError::Manifest(format!(
                    "输出文件 {target} 重复"
                )));
            }
        }
        let reserved: BTreeSet<_> = self
            .directories
            .iter()
            .cloned()
            .chain(reserved.into_iter().map(PathBuf::from))
            .flat_map(|path| {
                path_key(&path)
                    .ancestors()
                    .map(Path::to_path_buf)
                    .collect::<Vec<_>>()
            })
            .collect();
        for (key, target) in &occupied {
            let blocked = reserved.contains(key)
                || self.files.contains_key(key)
                || key
                    .ancestors()
                    .skip(1)
                    .any(|parent| self.files.contains_key(parent) || occupied.contains_key(parent));
            if blocked {
                return Err(ProjectMigrationError::Manifest(format!(
                    "输出文件 {target} 与项目路径冲突"
                )));
            }
        }
        Ok(())
    }

    pub(super) fn len(&self) -> usize {
        self.files.len()
    }

    pub(super) fn write(&self, root: &Path, staging: &Path) -> Result<(), ProjectMigrationError> {
        for dir in &self.directories {
            let path = staging.join(dir);
            fs::create_dir_all(&path).map_err(|err| ProjectMigrationError::Io {
                path,
                message: err.to_string(),
            })?;
        }
        for path in self.files.values() {
            copy_file(&root.join(path), &staging.join(path))?;
        }
        Ok(())
    }
}

pub(super) fn copy_file(source: &Path, target: &Path) -> Result<(), ProjectMigrationError> {
    let mut source = File::open(source).map_err(at(source))?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(at(parent))?;
    }
    let mut output = File::create_new(target).map_err(at(target))?;
    io::copy(&mut source, &mut output).map_err(at(target))?;
    output
        .set_permissions(source.metadata().map_err(at(target))?.permissions())
        .map_err(at(target))
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> ProjectMigrationError + '_ {
    |err| ProjectMigrationError::Io {
        path: path.to_path_buf(),
        message: err.to_string(),
    }
}

fn ensure_absent(path: &Path) -> Result<(), ProjectMigrationError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(ProjectMigrationError::OutputExists(path.to_path_buf())),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(at(path)(err)),
    }
}

pub(super) fn new_output_path(
    root: &Path,
    requested: &Path,
) -> Result<PathBuf, ProjectMigrationError> {
    let output = path::absolute(requested).map_err(at(requested))?;
    ensure_absent(&output)?;
    // 只解析已存在的祖先。后续统一使用解析后的路径，不能用另一个别名写入源工程。
    let mut parent = output.as_path();
    loop {
        parent = parent.parent().ok_or_else(|| {
            ProjectMigrationError::Manifest(format!("无法定位输出目录：{}", output.display()))
        })?;
        match fs::symlink_metadata(parent) {
            Ok(_) => break,
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(at(parent)(err)),
        }
    }
    let existing = canonical(parent)?;
    let suffix = output.strip_prefix(parent).expect("只沿着输出路径寻找祖先");
    if !existing.is_dir()
        || suffix
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(ProjectMigrationError::Manifest(format!(
            "输出路径不合法：{}",
            output.display()
        )));
    }
    let resolved = existing.join(suffix);
    let candidate = path_key(&resolved);
    let source = path_key(&canonical(root)?);
    if candidate.starts_with(&source) || source.starts_with(&candidate) {
        return Err(ProjectMigrationError::Problems(vec![format!(
            "[MIGRATE.OUTPUT_OVERLAP] 输出目录与源工程重叠：{}",
            requested.display()
        )]));
    }
    ensure_absent(&resolved)?;
    Ok(resolved)
}

pub(super) fn publish(staging: &Path, output: &Path) -> Result<(), ProjectMigrationError> {
    ensure_absent(output)?;
    fs::rename(staging, output).map_err(at(output))
}

pub(super) fn path_key(path: &Path) -> PathBuf {
    // Windows 的通常目录不区分大小写，预检时按同一目标比较。
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path.to_path_buf()
    }
}
