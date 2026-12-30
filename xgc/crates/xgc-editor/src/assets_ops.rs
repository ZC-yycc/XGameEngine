//! 项目资产清单：只读扫描清单内容目录，不解析模型 / 贴图，也不生成 `.meta`。
//! UI 缓存扫描结果，只在首次展开或用户刷新时重新访问文件系统。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use xgc_base::path::{is_prefab_path, normalize_project_relative};

use super::EditorState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AssetKind {
    Model,
    Material,
    Animation,
    Texture,
    Audio,
    Prefab,
    Script,
    Other,
}

impl AssetKind {
    pub(crate) fn from_path(path: &str) -> Self {
        if is_prefab_path(Path::new(path)) {
            return Self::Prefab;
        }
        let path = path.to_ascii_lowercase();
        if path.ends_with(".glb") || path.ends_with(".gltf") {
            Self::Model
        } else if path.ends_with(".anim.ron") {
            Self::Animation
        } else if path.ends_with(".mat") {
            Self::Material
        } else if path.ends_with(".png") || path.ends_with(".jpg") || path.ends_with(".jpeg") {
            Self::Texture
        } else if path.ends_with(".wav") {
            Self::Audio
        } else if path.ends_with(".lua") {
            Self::Script
        } else {
            Self::Other
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Material => "material",
            Self::Texture => "texture",
            Self::Audio => "audio",
            Self::Animation => "animation",
            Self::Prefab => "prefab",
            Self::Script => "script",
            Self::Other => "file",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetEntry {
    /// 项目相对路径，正斜杠。
    pub path: String,
    pub kind: AssetKind,
}

#[derive(Default)]
pub(crate) struct Scan {
    pub files: Vec<AssetEntry>,
    pub folders: BTreeSet<String>,
    pub failed: Option<String>,
}

impl EditorState {
    /// 扫描当前项目的内容目录；单场景 / 无项目时为空。完整清单去重、排序，界面只绘制可见行。
    pub fn assets(&self) -> Vec<AssetEntry> {
        self.collect_assets(false).files
    }

    /// 列出清单搜索目录下的 GLB / glTF、Lua 和 WAV。搜索目录只用于读取。
    pub(crate) fn browser_assets(&self) -> Scan {
        self.collect_assets(true)
    }

    fn collect_assets(&self, include_search_paths: bool) -> Scan {
        let Some(project) = &self.project else {
            return Scan::default();
        };
        let content = &project.manifest().content;
        let dirs: BTreeSet<_> = [
            Some(content.models.as_str()),
            Some(content.textures.as_str()),
            Some(content.audio.as_str()),
            Some(content.prefabs.as_str()),
            Some(content.scripts.as_str()),
            content.shaders.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter_map(|dir| normalize_project_relative(dir).ok())
        .collect();
        let mut entries = Scan::default();
        let mut visited = BTreeSet::new();
        for dir in dirs {
            // 内容根也可能指向链接，不能只在递归子目录时跳过。
            if plain_directory(project.root(), &dir) {
                walk(
                    project.root(),
                    Path::new(&dir),
                    &mut visited,
                    &mut entries,
                    false,
                );
            }
        }
        if include_search_paths {
            // Animation 只在工程根创建独立剪辑。仅收录这一层的变换剪辑，不遍历构建、缓存等目录。
            let root = project.root();
            if let Ok(files) = std::fs::read_dir(root) {
                for item in files.flatten() {
                    let Ok(path) = item.file_name().into_string() else {
                        continue;
                    };
                    if AssetKind::from_path(&path) == AssetKind::Animation
                        && visible_file(root, &path)
                    {
                        entries.files.push(AssetEntry {
                            kind: AssetKind::Animation,
                            path,
                        });
                    }
                }
            } else {
                entries.failed = Some("Project root".into());
            }
            for dir in project
                .manifest()
                .search_paths
                .iter()
                .filter_map(|s| normalize_project_relative(s).ok())
            {
                if plain_directory(project.root(), &dir) {
                    walk(
                        project.root(),
                        Path::new(&dir),
                        &mut visited,
                        &mut entries,
                        true,
                    );
                }
            }
        }
        entries
            .files
            .sort_by(|left, right| left.path.cmp(&right.path));
        entries
    }
}

/// 选择后文件或父目录仍可能被换成链接，预览和提交前重新检查。
pub(super) fn visible_file(root: &Path, relative: &str) -> bool {
    if normalize_project_relative(relative).ok().as_deref() != Some(relative) {
        return false;
    }
    let (dir, name) = relative.rsplit_once('/').unwrap_or(("", relative));
    !name.starts_with('.')
        && (dir.is_empty() || plain_directory(root, dir))
        && root
            .join(relative)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && !is_hidden_or_link(&m))
}

pub(super) fn plain_directory(root: &Path, relative: &str) -> bool {
    let mut path = root.to_path_buf();
    for part in relative.split('/') {
        if part.starts_with('.') {
            return false;
        }
        path.push(part);
        let Ok(meta) = path.symlink_metadata() else {
            return false;
        };
        if !meta.is_dir() || is_hidden_or_link(&meta) {
            return false;
        }
    }
    true
}

fn is_hidden_or_link(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // junction 会把扫描引到项目外；Windows 隐藏项也不一定有点号前缀。
        const HIDDEN_OR_REPARSE: u32 = 0x2 | 0x400;
        if meta.file_attributes() & HIDDEN_OR_REPARSE != 0 {
            return true;
        }
    }
    false
}

fn walk(
    root: &Path,
    dir: &Path,
    visited: &mut BTreeSet<PathBuf>,
    out: &mut Scan,
    search_only: bool,
) {
    let absolute = root.join(dir);
    let folder = dir.to_string_lossy().replace('\\', "/");
    let Ok(identity) = absolute.canonicalize() else {
        out.failed = Some(folder);
        return;
    };
    if !visited.insert(identity) {
        return;
    }
    let Ok(read) = std::fs::read_dir(absolute) else {
        out.failed = Some(folder);
        return;
    };
    out.folders.insert(folder.clone());
    // 排序统一在合并目录后进行，避免每个目录另存一份完整的文件项。
    for entry in read {
        let Ok(entry) = entry else {
            out.failed = Some(folder.clone());
            continue;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with('.') || name.to_ascii_lowercase().ends_with(".meta") {
            continue;
        }
        // 枚举到的名字不能被规范化成另一个文件；Unix 允许的反斜杠也不能当分隔符。
        if normalize_project_relative(name).ok().as_deref() != Some(name) {
            continue;
        }
        let Ok(meta) = entry.path().symlink_metadata() else {
            out.failed = Some(folder.clone());
            continue;
        };
        if is_hidden_or_link(&meta) {
            continue;
        }
        let path = dir.join(name);
        if meta.is_dir() {
            walk(root, &path, visited, out, search_only);
        } else if meta.is_file() {
            let relative = path.to_string_lossy().replace('\\', "/");
            let kind = AssetKind::from_path(&relative);
            if search_only
                && !matches!(
                    kind,
                    AssetKind::Model | AssetKind::Script | AssetKind::Audio
                )
            {
                continue;
            }
            out.files.push(AssetEntry {
                kind,
                path: relative,
            });
        }
    }
}
