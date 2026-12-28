//! 游戏身份随工程流转，数据目录由启动宿主选择。只读检查、空会话不创建目录。
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};
use xgc_base::GameId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataScope {
    Player,
    Preview,
    Automation,
}

#[derive(Clone, Debug)]
pub struct UserData {
    base: Option<PathBuf>,
    relative: PathBuf,
    scope: DataScope,
}

impl UserData {
    /// 独立世界没有工程身份，只按来源路径隔离。发布可迁移的游戏必须从工程打包。
    pub fn local(scope: DataScope, game_id: Option<&GameId>, source: &Path) -> Self {
        let key = match game_id {
            Some(id) => id.to_string(),
            None => {
                let path = source.canonicalize().unwrap_or_else(|_| source.to_owned());
                format!(
                    "standalone-{}",
                    blake3::hash(path.as_os_str().as_encoded_bytes()).to_hex()
                )
            }
        };
        Self::new(local_base(), scope, &key)
    }

    /// 供嵌入宿主指定用户数据基目录，仍按用途和游戏身份分区。
    pub fn at(base: &Path, scope: DataScope, game_id: &GameId) -> Self {
        Self::new(Some(base.to_owned()), scope, game_id.as_str())
    }

    fn new(base: Option<PathBuf>, scope: DataScope, key: &str) -> Self {
        let area = match scope {
            DataScope::Player => "Player",
            DataScope::Preview => "Preview",
            DataScope::Automation => "Automation",
        };
        Self {
            base: base.filter(|p| p.is_absolute()),
            relative: Path::new("XGC").join(area).join(key),
            scope,
        }
    }

    pub fn scope(&self) -> DataScope {
        self.scope
    }

    fn settings_path(&self) -> Result<PathBuf, String> {
        checked_path(&self.root()?, Path::new("settings.json")).map_err(|err| err.to_string())
    }

    /// 设置独立于槽位，只读启动不能留下文件。格式与字段由宿主管理。
    pub fn read_settings(&self) -> Result<Option<Vec<u8>>, String> {
        let path = self.settings_path()?;
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("{}：{err}", path.display())),
        }
    }

    pub fn write_settings(&self, bytes: &[u8]) -> Result<(), String> {
        let path = self.settings_path()?;
        crate::write_atomic(&path, bytes).map_err(|err| format!("{}：{err}", path.display()))
    }

    /// 在实际访问时检查链接，避免打开应用后重定向用户数据到另一款游戏或安装目录。
    pub fn root(&self) -> Result<PathBuf, String> {
        let base = self
            .base
            .as_ref()
            .ok_or("用户数据目录不可用，请检查本机用户配置")?;
        checked_path(base, &self.relative).map_err(|err| format!("用户数据目录不可用：{err}"))
    }
}

fn local_base() -> Option<PathBuf> {
    if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
    }
}

/// 调用方只传入已校验的相对路径。包括目标文件在内的每一级都拒绝链接和联接。
pub(crate) fn checked_path(base: &Path, relative: &Path) -> io::Result<PathBuf> {
    let mut path = base.to_owned();
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "无效的数据相对路径",
            ));
        };
        path.push(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if crate::project::is_link(&meta) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("用户数据路径不能经过链接：{}", path.display()),
                ))
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(path)
}
