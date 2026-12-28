//! 最近列表的位置由交互窗口决定。截图和无头检查不访问用户目录。
use std::{env, path::PathBuf};
use xgc_store::project::RecentProjects;

pub(super) fn local() -> RecentProjects {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state")))
    };
    base.filter(|p| p.is_absolute())
        .map(|p| RecentProjects::at(p.join("XGC/Editor/recent-projects.txt")))
        .unwrap_or_default()
}
