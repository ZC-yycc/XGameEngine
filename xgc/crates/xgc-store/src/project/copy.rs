//! 独立工程沿用场景登记、GUID 与项目 ID 水位。原项目只持锁读取，草稿只写入副本。
use super::{
    check_reserved_ids, project_parent, same_location, ProjectManifest, ProjectSession,
    PROJECT_CONFLICT, PROJECT_FILE,
};
use crate::{check_bytes, checked_document_bytes, Result, StoreError, SAVE_DIR};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use xgc_base::path::{is_source_asset, normalize_project_relative};
use xgc_world::WorldData;

fn release_root(path: &Path) -> bool {
    path.join("release.json").is_file() && path.join("Open-Editor.cmd").is_file()
}

impl ProjectSession {
    /// 以已校验的清单位置判断发布归属。搬迁整份发布目录后仍可识别。
    pub fn is_release_copy(&self) -> bool {
        project_parent(&self.manifest_path)
            .ancestors()
            .skip(1)
            .any(release_root)
    }

    /// 创建独占的新目录，成功后返回当前场景在副本中的位置。未编辑的场景保留原始字节。
    pub fn copy_project(
        &self,
        destination: &Path,
        scene: &str,
        path: &Path,
        original: &[u8],
        draft: Option<&WorldData>,
    ) -> Result<PathBuf> {
        let destination = new_directory(destination)?;
        let source = project_parent(&self.manifest_path);
        let (_lock, current) = self.lock_current_project()?;
        // 其他窗口可以领取新 ID。副本使用最新水位，其他配置变化要求作者重新打开。
        let mut expected = self.manifest.clone();
        expected.next_entity_id = current.manifest.next_entity_id;
        if expected != current.manifest || expected.next_entity_id < self.manifest.next_entity_id {
            return Err(StoreError::Format(PROJECT_CONFLICT.into()));
        }
        let active = self.current_scene_path(&current.manifest, scene, path)?;
        let check_source = || {
            check_bytes(&self.manifest_path, &current.bytes, PROJECT_CONFLICT)?;
            check_bytes(&active, original, "当前场景已被外部修改，请重新打开场景")
        };
        check_source()?;
        let replacement = draft
            .map(|data| {
                check_reserved_ids(data, &current.manifest, "场景")?;
                checked_document_bytes("world", data)
            })
            .transpose()?;
        let bytes = replacement.as_deref().unwrap_or(original);
        let files = Files::new(&current.manifest, &active, bytes)?;
        let mut output = Output::create(destination)?;
        files.copy_tree(source, Path::new(""), &mut output)?;
        for file in &files.required {
            if !output.root.join(file).is_file() {
                return Err(StoreError::Format(format!(
                    "未复制到登记文件：{}",
                    file.display()
                )));
            }
        }
        let copied = output
            .root
            .join(current.manifest.normalized("场景", scene)?);
        check_bytes(&copied, bytes, "复制过程中当前场景发生变化")?;
        check_source()?;
        // 清单最后写，避免把仍在复制的目录当成项目载入。回读每个场景及插件登记后才交给编辑器。
        output
            .file(Path::new(PROJECT_FILE))?
            .write_all(&current.bytes)?;
        let project = ProjectSession::open(&output.root)?;
        for file in &current.manifest.scene_catalog.files {
            let mut world = project.project_components().create_world();
            project
                .restore_scene(&file.world, &mut world)
                .map_err(|err| {
                    StoreError::Format(format!("副本场景 {} 不可用：{err}", file.world))
                })?;
        }
        output.committed = true;
        Ok(copied)
    }
}

fn new_directory(path: &Path) -> Result<PathBuf> {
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

struct Files<'a> {
    active: &'a Path,
    bytes: &'a [u8],
    required: BTreeSet<PathBuf>,
    content: Vec<PathBuf>,
}

impl<'a> Files<'a> {
    fn new(manifest: &ProjectManifest, active: &'a Path, bytes: &'a [u8]) -> Result<Self> {
        // 登记用正斜杠，read_dir 返回平台分隔符。比较前统一为本地格式，保留实际文件名。
        let relative = |field, name: &str| -> Result<PathBuf> {
            Ok(manifest.normalized(field, name)?.split('/').collect())
        };
        let mut required: BTreeSet<_> = manifest
            .scene_catalog
            .files
            .iter()
            .map(|file| relative("场景", &file.world))
            .collect::<Result<_>>()?;
        if let Some(input) = &manifest.input {
            required.insert(relative("input", input)?);
        }
        for plugin in &manifest.native_plugins {
            required.insert(relative("metadata", &plugin.metadata)?);
            required.insert(relative("library", &plugin.library)?);
        }
        let c = &manifest.content;
        let content = [&c.models, &c.textures, &c.audio, &c.scripts, &c.prefabs]
            .into_iter()
            .chain(c.shaders.iter().filter(|s| !s.trim().is_empty()))
            .chain(&manifest.search_paths)
            .map(|dir| relative("内容目录", dir))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            active,
            bytes,
            required,
            content,
        })
    }

    fn copy_tree(&self, root: &Path, dir: &Path, out: &mut Output) -> Result<()> {
        for entry in fs::read_dir(root.join(dir))? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| StoreError::Format("文件名无法表示为 UTF-8".into()))?;
            // 不带走版本控制、自动保存、工程锁、授权、玩家存档和构建产物。
            if name.starts_with('.')
                || (dir.as_os_str().is_empty()
                    && [
                        SAVE_DIR,
                        "target",
                        "dist",
                        PROJECT_FILE,
                        "project.xgc.in",
                        "files.txt",
                    ]
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(name)))
            {
                continue;
            }
            let rel = dir.join(name);
            let meta = fs::symlink_metadata(entry.path())?;
            if is_link(&meta) || (!meta.is_dir() && !meta.is_file()) {
                return Err(StoreError::Format(format!(
                    "无法独立复制链接或特殊文件：{}",
                    rel.display()
                )));
            }
            let content = rel
                .ancestors()
                .any(|ancestor| self.content.iter().any(|p| same_location(p, ancestor)));
            if meta.is_dir() {
                if entry.path().join(PROJECT_FILE).try_exists()? {
                    return Err(StoreError::Format(format!(
                        "工程内嵌套了其他工程：{}",
                        rel.display()
                    )));
                }
                if content {
                    out.directory(&rel)?;
                }
                self.copy_tree(root, &rel, out)?;
            } else if same_location(&entry.path(), self.active) {
                out.file(&rel)?.write_all(self.bytes)?;
            } else if content
                || is_source_asset(name)
                || self.required.iter().any(|p| same_location(p, &rel))
            {
                let mut input = File::open(entry.path())?;
                let mut file = out.file(&rel)?;
                io::copy(&mut input, &mut file)?;
            }
        }
        Ok(())
    }
}

fn is_link(meta: &fs::Metadata) -> bool {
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
struct Output {
    root: PathBuf,
    directories: BTreeSet<PathBuf>,
    files: Vec<PathBuf>,
    committed: bool,
}

impl Output {
    fn create(root: PathBuf) -> Result<Self> {
        fs::create_dir(&root).map_err(|err| match err.kind() {
            io::ErrorKind::AlreadyExists => {
                StoreError::Format("目标已存在，请换一个新文件夹".into())
            }
            _ => err.into(),
        })?;
        Ok(Self {
            root,
            directories: BTreeSet::new(),
            files: Vec::new(),
            committed: false,
        })
    }

    fn directory(&mut self, relative: &Path) -> Result<()> {
        if relative.as_os_str().is_empty() || self.directories.contains(relative) {
            return Ok(());
        }
        self.directory(project_parent_or_empty(relative))?;
        fs::create_dir(self.root.join(relative))?;
        self.directories.insert(relative.to_owned());
        Ok(())
    }

    fn file(&mut self, relative: &Path) -> Result<File> {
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
        let _ = fs::remove_dir(&self.root);
    }
}
