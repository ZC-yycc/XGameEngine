//! 每用户的工程历史。只保存目录，不保存项目内容、插件授权或玩家数据。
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
    roots: Vec<PathBuf>,
}

impl RecentProjects {
    pub fn at(file: PathBuf) -> Self {
        let roots = read(&file).unwrap_or_default();
        Self {
            file: Some(file),
            roots,
        }
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    pub fn remember(&mut self, root: &Path, replaced: Option<&Path>) -> Result<()> {
        if !root.is_absolute() || root.to_str().is_none_or(|p| p.contains(['\n', '\r'])) {
            return Err(StoreError::Format("此路径不能写入最近工程列表".into()));
        }
        let update = |roots: &mut Vec<PathBuf>| {
            roots.retain(|p| !super::same_location(p, root) && Some(p.as_path()) != replaced);
            roots.insert(0, root.to_owned());
            roots.truncate(LIMIT);
        };
        update(&mut self.roots);
        let Some(file) = self.file.as_ref() else {
            return Ok(());
        };
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        // 多个编辑器窗口共用列表。持锁重读后合并，避免旧窗口把其他工程挤掉。
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(file.with_extension("lock"))?;
        lock.lock()?;
        let mut roots = read(file)?;
        update(&mut roots);
        let content = roots
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        stage_and_replace(file, content.as_bytes(), |temp| Ok(fs::rename(temp, file)?))?;
        self.roots = roots;
        Ok(())
    }
}

fn read(file: &Path) -> Result<Vec<PathBuf>> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(text
            .lines()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .take(LIMIT)
            .collect()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(vec![]),
        Err(err) => Err(err.into()),
    }
}
