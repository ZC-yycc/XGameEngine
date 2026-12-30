//! 玩家目录有独立的所有权清单，不能让普通组包覆盖启动程序或用户的其它文件。
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use xgc_base::{path::normalize_project_relative, GameId};

use super::manifest::check_entries;
use super::publish::{
    conflict, directory_exists, lock, metadata, output_path, reject_nested_package, resolve_path,
    within, Staging,
};
use super::{CookContent, CookedFile};

mod archive;
pub(crate) use archive::Payload;
pub use archive::{assemble, Archive};

const PREVIOUS: &str = ".xgc-game-previous-";

/// 由构建者固化在启动程序中。运行时绝不从工程或包中取得插件许可。
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameLaunch {
    pub name: String,
    pub version: String,
    pub diagnostics: bool,
    pub icon: bool,
    pub package: String,
    pub index: String,
    pub publisher: Option<String>,
    pub grants: Vec<String>,
}

impl GameLaunch {
    pub fn executable(&self) -> Result<String, String> {
        let name = &self.name;
        if name.starts_with('.')
            || name.contains(['/', '\\'])
            || normalize_project_relative(name).as_ref() != Ok(name)
            || name.to_ascii_lowercase().ends_with(".exe")
        {
            return Err("name 必须是有效的应用名，不含路径与 .exe 后缀".into());
        }
        Ok(format!("{name}.exe"))
    }
}

#[derive(Debug, PartialEq)]
struct Receipt {
    package: String,
    entry: String,
    files: BTreeMap<String, CookedFile>,
}

// 从成品推导文件和逻辑条目，不信任清单中的路径来认领用户文件。
fn inspect(dir: &Path, id: &GameId) -> Result<Option<Receipt>, String> {
    if !directory_exists(dir)? {
        return Ok(None);
    }
    let path = fs::read_dir(dir)
        .map_err(|_| conflict(dir))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|ext| ext == "xgpak"))
        .ok_or_else(|| conflict(dir))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| conflict(dir))?;
    let archive = Archive::open(&path, None)?;
    check_entries(dir, name, [archive.exe.path.as_str()].into_iter(), false)?;
    let mut files = BTreeMap::new();
    files.insert(archive.exe.path.clone(), archive.exe.clone());
    files.insert(
        name.into(),
        CookedFile {
            path: name.into(),
            size: archive.size,
            hash: archive.digest.clone(),
        },
    );
    let manifest = archive
        .verify(None, |_| None)
        .map_err(|e| e.join("\n"))?
        .manifest;
    let CookContent::Playable { scene_catalog, .. } = manifest.content else {
        return Err("导出需要可运行包".into());
    };
    if manifest.runtime.game_id.as_ref() != Some(id) {
        return Err(conflict(dir));
    }
    // 构建差异保留包内条目，便于定位引起体积变化的资源。
    for file in manifest.files {
        files.insert(format!("{name}/{}", file.path), file);
    }
    Ok(Some(Receipt {
        package: manifest.signature,
        entry: scene_catalog.entry_scene,
        files,
    }))
}

pub(super) fn contains_game(dir: &Path) -> Result<bool, String> {
    if !dir.is_dir() {
        return Ok(false);
    }
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("xgpak"))
            && path.with_extension("exe").is_file()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 只比较已复核的清单，编辑器无需再次读取可能已经换走的旧目录。
#[derive(Debug, Serialize, Deserialize)]
pub struct BuildReport {
    pub previous: Option<String>,
    pub package: String,
    pub entry: String,
    pub items: Vec<BuildItem>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BuildItem {
    pub path: String,
    pub size: u64,
    pub change: BuildChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildChange {
    Added,
    Removed,
    Changed,
    Unchanged,
}

impl BuildReport {
    fn compare(old: Option<&Receipt>, new: &Receipt) -> Self {
        let mut items = Vec::new();
        for (path, file) in &new.files {
            let change = match old.and_then(|r| r.files.get(path)) {
                Some(previous) if previous.hash == file.hash => BuildChange::Unchanged,
                Some(_) => BuildChange::Changed,
                None => BuildChange::Added,
            };
            items.push(BuildItem {
                path: path.clone(),
                size: file.size,
                change,
            });
        }
        if let Some(old) = old {
            for (path, file) in &old.files {
                if !new.files.contains_key(path) {
                    items.push(BuildItem {
                        path: path.clone(),
                        size: file.size,
                        change: BuildChange::Removed,
                    });
                }
            }
        }
        Self {
            previous: old.map(|r| r.package.clone()),
            package: new.package.clone(),
            entry: new.entry.clone(),
            items,
        }
    }
}

/// 在同盘带标记的暂存目录组装玩家目录，打包锁与开发用临时文件不随成品搬迁。
/// build 取得普通组包的输出位置及独立玩家目录，须在返回前完成启动复验。
pub fn publish(
    project: &Path,
    output: &Path,
    id: &GameId,
    build: impl FnOnce(&Path, &Path) -> Result<GameLaunch, String>,
) -> Result<BuildReport, String> {
    let source = resolve_path(project)?;
    let output = output_path(output)?;
    reject_nested_package(&output)?;
    let parent = output.parent().ok_or("缺少输出父目录")?;
    let name = output
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("输出目录名无效")?;
    let previous = parent.join(format!("{PREVIOUS}{name}"));
    if name.to_ascii_lowercase().starts_with(PREVIOUS)
        || within(&source, &output)
        || within(&source, &previous)
        || within(&output, &source)
    {
        return Err(conflict(&output));
    }
    for path in parent.ancestors() {
        if metadata(&path.join("project.xgc"))?.is_some()
            || (path.join("release.json").is_file() && path.join("Open-Editor.cmd").is_file())
        {
            return Err(format!(
                "禁止导出到工程、工具包或玩家目录内部：{}",
                path.display()
            ));
        }
    }
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let _lock = lock(parent)?;
    let mut old = inspect(&output, id)?;
    let mut backup = inspect(&previous, id)?;
    if old.is_none() && backup.is_some() {
        fs::rename(&previous, &output).map_err(|err| format!("恢复旧游戏失败：{err}"))?;
        old = backup.take();
    }
    let stage = Staging::new(parent)?;
    let dir = stage.package();
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let app = build(&stage.worlds(), &dir)?;
    let receipt = inspect(&dir, id)?.ok_or("找不到独立游戏")?;
    let pak = format!("{}.xgpak", app.name);
    if receipt.package != app.package || receipt.files.get(&pak).is_none_or(|f| f.hash != app.index)
    {
        return Err("启动复验后包身份发生变化".into());
    }
    if inspect(&output, id)? != old || inspect(&previous, id)? != backup {
        return Err("发布期间旧游戏发生变化".into());
    }
    if backup.is_some() {
        stage.retire(&previous)?;
    }
    if old.is_some() {
        fs::rename(&output, &previous).map_err(|e| format!("无法备份旧游戏：{e}"))?;
    }
    if let Err(err) = fs::rename(&dir, &output) {
        if old.is_some() {
            fs::rename(&previous, &output)
                .map_err(|e| format!("切换失败：{err}，请从 {} 恢复：{e}", previous.display()))?;
        }
        return Err(format!("切换玩家目录失败：{err}"));
    }
    Ok(BuildReport::compare(old.as_ref(), &receipt))
}
