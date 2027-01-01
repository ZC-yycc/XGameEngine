//! 标题、最近工程和导出共用清单的实际位置。缩略结果只供排版，文件操作始终使用原路径。
use super::project_kind;
use crate::scene_ops::{display_path, recent::List};
use crate::EditorState;
use std::path::{Path, PathBuf, MAIN_SEPARATOR_STR};

#[derive(Clone, PartialEq, Eq)]
pub struct Location {
    name: String,
    kind: &'static str,
    folder: String,
}

pub(crate) struct Opened {
    pub(crate) location: Location,
    pub(crate) replaced: Option<PathBuf>,
}

impl Location {
    pub(crate) fn read(manifest: &Path, name: String) -> Self {
        Self {
            name,
            kind: project_kind(manifest),
            folder: display_path(manifest.parent().unwrap_or(manifest)),
        }
    }

    pub fn folder(&self) -> &str {
        &self.folder
    }
    pub fn kind(&self) -> &'static str {
        self.kind
    }
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn label(&self, recent: &List, fits: impl FnMut(&str) -> bool) -> String {
        let name = Path::new(&self.folder)
            .file_name()
            .is_none_or(|leaf| leaf != self.name.as_str())
            .then_some(self.name.as_str());
        folder_label(&self.folder, name, recent, fits)
    }
}

impl EditorState {
    pub fn project_location(&self) -> Option<&Location> {
        self.opened_project.as_ref().map(|open| &open.location)
    }

    pub fn window_title(&self) -> String {
        match self.project_location() {
            Some(loc) => format!(
                "XGC Editor  |  {}   {}  |  {}",
                loc.kind, loc.name, loc.folder
            ),
            None => "XGC Editor".into(),
        }
    }
}

/// 保留每组同名目录从末端算起的第一个分歧。多份工程可能分别在不同层分叉。
pub(in crate::scene_ops) fn folder_label(
    folder: &str,
    name: Option<&str>,
    recent: &List,
    mut fits: impl FnMut(&str) -> bool,
) -> String {
    let full = name.map_or_else(|| folder.to_owned(), |s| format!("{s}    {folder}"));
    if fits(&full) {
        return full;
    }
    let root = Path::new(folder);
    let parts: Vec<_> = root.components().rev().collect();
    let Some(leaf) = parts.first() else {
        return String::new();
    };
    let leaf = leaf.as_os_str().to_string_lossy();
    let mut keep = vec![false; parts.len()];
    keep[0] = true;
    for other in recent.folders() {
        let other = Path::new(other);
        if other == root {
            continue;
        }
        let same = root
            .components()
            .rev()
            .zip(other.components().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if let Some(branch) = keep.get_mut(same) {
            *branch = true;
        }
    }
    // 无同名项时也尽量给出父目录。盘符和根分隔符始终成组显示。
    if keep.len() > 1 && !keep[1..].contains(&true) {
        keep[1] = true;
    }
    if keep.last() == Some(&true)
        && matches!(parts.last(), Some(std::path::Component::Prefix(_)))
        && keep.len() > 1
    {
        let separator = keep.len() - 2;
        keep[separator] = true;
    }
    let mut compact = PathBuf::new();
    let mut omitted = false;
    for (part, show) in parts.iter().zip(keep).rev() {
        if show {
            if omitted {
                compact.push("…");
            }
            compact.push(part.as_os_str());
        }
        omitted = !show;
    }
    let short = compact.to_string_lossy();
    if let Some(name) = name {
        let label = format!("{name}    {short}");
        if fits(&label) {
            return label;
        }
    }
    if fits(&short) {
        return short.into_owned();
    }
    let last = format!("…{MAIN_SEPARATOR_STR}{leaf}");
    if fits(&last) {
        return last;
    }
    // 仅缩短显示值。让实际字体测量可用宽度，末尾的版本号优先保留。
    let indices: Vec<_> = leaf.char_indices().map(|(offset, _)| offset).collect();
    let cut = indices.partition_point(|&i| !fits(&format!("…{}", &leaf[i..])));
    if let Some(i) = indices.get(cut) {
        format!("…{}", &leaf[*i..])
    } else if fits("…") {
        "…".into()
    } else {
        String::new()
    }
}
