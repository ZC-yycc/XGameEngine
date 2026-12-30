//! 新建和另存工程共用目标目录规则。已有空目录的所有权始终属于用户。
use super::PROJECT_FILE;
use crate::{Result, StoreError};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use xgc_base::path::normalize_project_relative;

pub(super) fn release_root(path: &Path) -> bool {
    path.join("release.json").is_file() && path.join("Open-Editor.cmd").is_file()
}

pub(super) fn new_directory(path: &Path) -> Result<PathBuf> {
    let invalid = || StoreError::Format("请输入新工程文件夹的绝对路径，父目录必须已存在".into());
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(invalid)?;
    if !path.is_absolute() || normalize_project_relative(name).as_deref() != Ok(name) {
        return Err(invalid());
    }
    let parent = path
        .parent()
        .ok_or_else(invalid)?
        .canonicalize()
        .map_err(|_| invalid())?;
    if !parent.is_dir() {
        return Err(invalid());
    }
    for ancestor in parent.ancestors() {
        if ancestor.join(PROJECT_FILE).try_exists()? || release_root(ancestor) {
            return Err(StoreError::Format(
                "请把新工程放在其他工程和发布目录之外".into(),
            ));
        }
    }
    Ok(parent.join(name))
}

pub(crate) fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // 目录联接不是普通符号链接，也可能指向项目之外。
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

// 只清理本次独占创建的文件和空目录。出错后即使有第三方写入，也不递归删除目录。
pub(super) struct Output {
    pub(super) root: PathBuf,
    owns_root: bool,
    directories: BTreeSet<PathBuf>,
    files: Vec<PathBuf>,
    pub(super) committed: bool,
}

impl Output {
    pub(super) fn create(root: PathBuf) -> Result<Self> {
        fs::create_dir(&root).map_err(|err| match err.kind() {
            io::ErrorKind::AlreadyExists => {
                StoreError::Format("目标已存在，请换一个新文件夹".into())
            }
            _ => err.into(),
        })?;
        Ok(Self::track(root, true))
    }

    // 预览和提交共用同一条规则。返回目录是否已由用户创建，预览绝不试写。
    pub(super) fn check_empty(root: &Path) -> Result<bool> {
        match fs::symlink_metadata(root) {
            Ok(meta)
                if !is_link(&meta) && meta.is_dir() && fs::read_dir(root)?.next().is_none() =>
            {
                Ok(true)
            }
            Ok(_) => Err(StoreError::Format(
                "请选择空文件夹或新文件夹，不能使用链接或覆盖已有文件".into(),
            )),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(err.into()),
        }
    }

    pub(super) fn empty(root: PathBuf) -> Result<Self> {
        if Self::check_empty(&root)? {
            Ok(Self::track(root, false))
        } else {
            Self::create(root)
        }
    }

    fn track(root: PathBuf, owns_root: bool) -> Self {
        Self {
            root,
            owns_root,
            directories: BTreeSet::new(),
            files: Vec::new(),
            committed: false,
        }
    }

    pub(super) fn directory(&mut self, relative: &Path) -> Result<()> {
        if relative.as_os_str().is_empty() || self.directories.contains(relative) {
            return Ok(());
        }
        self.directory(project_parent_or_empty(relative))?;
        fs::create_dir(self.root.join(relative))?;
        self.directories.insert(relative.to_owned());
        Ok(())
    }

    pub(super) fn file(&mut self, relative: &Path) -> Result<File> {
        self.directory(project_parent_or_empty(relative))?;
        let path = self.root.join(relative);
        let file = File::create_new(&path)?;
        self.files.push(path);
        Ok(file)
    }
}

fn project_parent_or_empty(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new(""))
}

impl Drop for Output {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for file in self.files.iter().rev() {
            let _ = fs::remove_file(file);
        }
        for dir in self.directories.iter().rev() {
            let _ = fs::remove_dir(self.root.join(dir));
        }
        if self.owns_root {
            let _ = fs::remove_dir(&self.root);
        }
    }
}
