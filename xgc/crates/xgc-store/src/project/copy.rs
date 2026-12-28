//! 独立工程沿用场景登记、GUID 与项目 ID 水位。原项目只持锁读取，草稿只写入副本。
use super::output::{is_link, new_directory, release_root, Output};
use super::{
    check_reserved_ids, project_parent, same_location, ProjectManifest, ProjectSession,
    PROJECT_CONFLICT, PROJECT_FILE,
};
use crate::{check_bytes, checked_document_bytes, Result, StoreError, SAVE_DIR};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use xgc_base::path::is_source_asset;
use xgc_world::WorldData;

impl ProjectSession {
    /// 以已校验的清单位置判断发布归属。搬迁整份发布目录后仍可识别。
    pub fn is_release_copy(&self) -> bool {
        self.release_directory().is_some()
    }

    /// 默认游戏输出放在整个开发工具包旁，避免下次构建工具包时被替换。
    pub fn release_directory(&self) -> Option<&Path> {
        project_parent(&self.manifest_path)
            .ancestors()
            .skip(1)
            .find(|dir| release_root(dir))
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
        self.check_configuration(&current.manifest)?;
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
        let mut copied_manifest = current.manifest.clone();
        copied_manifest.game_id = xgc_base::GameId::generate()?;
        output
            .file(Path::new(PROJECT_FILE))?
            .write_all(super::manifest_text(&copied_manifest)?.as_bytes())?;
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
                || (dir.as_os_str().is_empty()
                    && matches!(name, "export.windows.json" | "PROJECT-LICENSES.txt"))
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
