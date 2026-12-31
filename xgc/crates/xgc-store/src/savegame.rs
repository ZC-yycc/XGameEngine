//! 存档槽路径、RON 读写与只读查询。
//!
//! 模型与体检规则在 `xgc-world::savegame`（脚本 crate 不依赖 `xgc-store`，宿主和
//! 脚本必须共享同一份 `SaveGame` 定义）；这里只负责用户数据目录下的路径与落盘。路径校验
//! 走 `xgc_base::path::normalize_project_relative`，原子写走本 crate 的
//! `write_atomic` —— 存档不留半截文件，读档不建目录、不修内容。

use std::path::{Path, PathBuf};

use xgc_base::path::{normalize_project_relative, PathDefect};
use xgc_world::SaveGame;

pub const SAVE_DIR: &str = "Saves";
pub const SAVE_EXTENSION: &str = "sav";

/// 存档路径不合规 / 读写 / 解析 / 体检失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    InvalidSlot { slot: String, defect: PathDefect },
    Io { path: String, message: String },
    Parse { path: String, message: String },
    Invalid { path: String, defects: Vec<String> },
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSlot { slot, defect } => {
                write!(f, "存档名 '{slot}' 不能当文件名用：{defect}")
            }
            Self::Io { path, message } => write!(f, "存档读写失败 '{path}': {message}"),
            Self::Parse { path, message } => write!(f, "存档解析失败 '{path}': {message}"),
            Self::Invalid { path, defects } => {
                write!(f, "存档内容不合法 '{path}': {}", defects.join("; "))
            }
        }
    }
}

impl std::error::Error for SaveError {}

/// `slot` → 用户数据相对路径（`Saves/<slot>.sav`）。
///
/// 允许子目录，但整条路径必须过项目相对路径校验；结尾的 `/`、`\` 和 `.sav`
/// 都吃掉，`slot1` 与 `slot1.sav` 是同一个槽。
pub fn save_slot_relative(slot: &str) -> Result<String, SaveError> {
    let trimmed = slot.trim();
    if trimmed.is_empty() {
        return Err(SaveError::InvalidSlot {
            slot: slot.to_owned(),
            defect: PathDefect::Empty,
        });
    }
    let trimmed = trimmed.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err(SaveError::InvalidSlot {
            slot: slot.to_owned(),
            defect: PathDefect::Empty,
        });
    }
    let base = trimmed
        .strip_suffix(&format!(".{SAVE_EXTENSION}"))
        .unwrap_or(trimmed);
    // 先校验槽名再拼 `.sav`：`..` 直接接后缀会变成合法文件名 `...sav`，
    // 越界请求就绕过 `normalize_project_relative` 的父目录检查。
    let base = normalize_project_relative(base).map_err(|defect| SaveError::InvalidSlot {
        slot: slot.to_owned(),
        defect,
    })?;
    let relative = format!("{SAVE_DIR}/{base}.{SAVE_EXTENSION}");
    normalize_project_relative(&relative).map_err(|defect| SaveError::InvalidSlot {
        slot: slot.to_owned(),
        defect,
    })
}

fn checked(root: &Path, relative: &str) -> Result<PathBuf, SaveError> {
    crate::user_data::checked_path(root, Path::new(relative)).map_err(|err| SaveError::Io {
        path: relative.to_owned(),
        message: err.to_string(),
    })
}

/// `slot` 对应的路径，拒绝经过链接，不创建目录。
pub fn save_slot_path(root: &Path, slot: &str) -> Result<PathBuf, SaveError> {
    checked(root, &save_slot_relative(slot)?)
}

/// 成功存档的墙钟分项。仅用于当前进程的诊断，不进入文件。
#[derive(Debug, Default, Clone, Copy, serde::Serialize)]
pub struct SaveWriteTimes {
    pub bytes: usize,
    pub validate_ns: u64,
    pub encode_ns: u64,
    pub path_ns: u64,
    pub prepare_ns: u64,
    pub create_ns: u64,
    pub write_ns: u64,
    pub sync_ns: u64,
    pub close_ns: u64,
    pub replace_ns: u64,
    pub replaced: bool,
}

#[derive(Debug)]
pub struct SaveReceipt {
    pub relative: String,
    pub times: SaveWriteTimes,
}

/// 先体检与排序，再原子替换。内容一致的写入不会重新同步文件。
pub fn write_save(root: &Path, slot: &str, save: &SaveGame) -> Result<SaveReceipt, SaveError> {
    use std::time::Instant;
    let begin = Instant::now();
    let relative = save_slot_relative(slot)?;
    let mut save = save.clone();
    save.validated().map_err(|defects| SaveError::Invalid {
        path: relative.clone(),
        defects,
    })?;
    let validated = Instant::now();
    let text =
        ron::ser::to_string_pretty(&save, ron::ser::PrettyConfig::default()).map_err(|e| {
            SaveError::Io {
                path: relative.clone(),
                message: e.to_string(),
            }
        })?;
    let encoded = Instant::now();
    let path = checked(root, &relative)?;
    let checked = Instant::now();
    let mut times = SaveWriteTimes {
        bytes: text.len(),
        validate_ns: (validated - begin).as_nanos() as u64,
        encode_ns: (encoded - validated).as_nanos() as u64,
        path_ns: (checked - encoded).as_nanos() as u64,
        ..Default::default()
    };
    crate::replace_atomic(&path, text.as_bytes(), None, Some(&mut times)).map_err(|e| {
        SaveError::Io {
            path: relative.clone(),
            message: e.to_string(),
        }
    })?;
    // 包含原文比较、父目录准备以及计时分项之外的文件操作。
    times.prepare_ns = checked.elapsed().as_nanos() as u64
        - times.create_ns
        - times.write_ns
        - times.sync_ns
        - times.close_ns
        - times.replace_ns;
    Ok(SaveReceipt { relative, times })
}

/// 读一份存档（只读；解析 + 体检失败都拒绝加载）。
pub fn read_save(root: &Path, slot: &str) -> Result<SaveGame, SaveError> {
    let relative = save_slot_relative(slot)?;
    let path = checked(root, &relative)?;
    let text = std::fs::read_to_string(&path).map_err(|e| SaveError::Io {
        path: relative.clone(),
        message: e.to_string(),
    })?;
    let mut save: SaveGame = ron::from_str(&text).map_err(|e| SaveError::Parse {
        path: relative.clone(),
        message: format!("{e:#}"),
    })?;
    save.validated().map_err(|defects| SaveError::Invalid {
        path: relative,
        defects,
    })?;
    Ok(save)
}

/// 存档文件是否存在（只读，不解析）。
pub fn save_exists(root: &Path, slot: &str) -> bool {
    save_slot_path(root, slot).is_ok_and(|path| path.is_file())
}

/// 删除存档；不存在返回 `false`。
pub fn delete_save(root: &Path, slot: &str) -> Result<bool, SaveError> {
    let path = save_slot_path(root, slot)?;
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(SaveError::Io {
            path: slot.to_owned(),
            message: e.to_string(),
        }),
    }
}

/// 列出 `Saves/` 直接子项的槽名（不含扩展名，升序）；子目录与暂存文件不算。
pub fn list_saves(root: &Path) -> Vec<String> {
    let Ok(dir) = checked(root, SAVE_DIR) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let suffix = format!(".{SAVE_EXTENSION}");
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            let stem = name.strip_suffix(&suffix)?;
            (!stem.is_empty() && save_exists(root, stem)).then(|| stem.to_owned())
        })
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_normalization_and_rejections() {
        assert_eq!(save_slot_relative("slot1").unwrap(), "Saves/slot1.sav");
        assert_eq!(
            save_slot_relative(" slot1.sav ").unwrap(),
            "Saves/slot1.sav"
        );
        assert_eq!(
            save_slot_relative("chapter1/slot2/").unwrap(),
            "Saves/chapter1/slot2.sav"
        );
        for bad in [
            "", "   ", "/", ".", "..", ".sav", "../x", "a:b", "CON", "x?",
        ] {
            assert!(
                matches!(save_slot_relative(bad), Err(SaveError::InvalidSlot { .. })),
                "{bad:?} should be rejected"
            );
        }
    }
}
