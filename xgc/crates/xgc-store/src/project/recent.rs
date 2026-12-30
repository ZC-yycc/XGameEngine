//! 每用户的最近目录和固定顺序。固定项在前，不挤占十条最近记录。
use super::same_location;
use crate::{stage_and_replace, Result, StoreError};
use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
};

const LIMIT: usize = 10;

#[derive(Default)]
pub struct RecentProjects {
    file: Option<PathBuf>,
    list: List,
}

#[derive(Default)]
struct List {
    roots: Vec<PathBuf>,
    pinned: usize,
}

impl List {
    fn index(&self, root: &Path) -> Option<usize> {
        self.roots.iter().position(|p| same_location(p, root))
    }

    fn remove(&mut self, path: &Path) -> bool {
        let Some(i) = self.index(path) else {
            return false;
        };
        self.roots.remove(i);
        if i < self.pinned {
            self.pinned -= 1;
            true
        } else {
            false
        }
    }

    fn insert(&mut self, root: &Path, pin: bool) {
        if pin {
            self.roots.insert(0, root.to_owned());
            self.pinned += 1;
        } else {
            self.roots.insert(self.pinned, root.to_owned());
            self.roots.truncate(LIMIT + self.pinned);
        }
    }

    // 每行一个绝对路径。星号只标识固定项，不能出现在绝对路径的开头。
    fn text(&self) -> String {
        self.roots
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let marker = if i < self.pinned { "*" } else { "" };
                format!("{marker}{}", p.display())
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl RecentProjects {
    pub fn at(file: PathBuf) -> Self {
        let list = read(&file).unwrap_or_default();
        Self {
            file: Some(file),
            list,
        }
    }

    pub fn reload(&mut self) -> Result<()> {
        if let Some(file) = &self.file {
            self.list = read(file)?;
        }
        Ok(())
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.list.roots
    }

    pub fn is_pinned(&self, root: &Path) -> bool {
        self.list.index(root).is_some_and(|i| i < self.list.pinned)
    }

    pub fn set_pinned(&mut self, root: &Path, pin: bool) -> Result<()> {
        self.update(|list| {
            let index = list
                .index(root)
                .ok_or_else(|| StoreError::Format("此目录已不在最近工程中".into()))?;
            if (index < list.pinned) != pin {
                let path = list.roots[index].clone();
                list.remove(&path);
                list.insert(&path, pin);
            }
            Ok(())
        })
    }

    pub fn remember(&mut self, root: &Path, replaced: Option<&Path>) -> Result<()> {
        if !root.is_absolute() || root.to_str().is_none_or(|p| p.contains(['\n', '\r'])) {
            return Err(StoreError::Format("此路径不能写入最近工程列表".into()));
        }
        self.update(|list| {
            let pinned = list.remove(root);
            let relocated = replaced.is_some_and(|old| list.remove(old));
            list.insert(root, pinned || relocated);
            Ok(())
        })
    }

    // 多窗口持锁重读，只改选中的路径。原子替换失败时保留本窗口原来显示的列表。
    fn update(&mut self, update: impl FnOnce(&mut List) -> Result<()>) -> Result<()> {
        let Some(file) = self.file.as_ref() else {
            return update(&mut self.list);
        };
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(file.with_extension("lock"))?;
        lock.lock()?;
        let mut list = read(file)?;
        update(&mut list)?;
        stage_and_replace(file, list.text().as_bytes(), |temp| {
            Ok(fs::rename(temp, file)?)
        })?;
        self.list = list;
        Ok(())
    }
}

fn read(file: &Path) -> Result<List> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(List::default()),
        Err(err) => return Err(err.into()),
    };
    let mut list = List::default();
    for line in text.lines().rev() {
        let marked = line.strip_prefix('*');
        let path = Path::new(marked.unwrap_or(line));
        if path.is_absolute() {
            list.remove(path);
            list.insert(path, marked.is_some());
        }
    }
    Ok(list)
}
