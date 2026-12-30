//! 独立工程沿用场景登记、GUID 与项目 ID 水位。原项目只持锁读取，草稿只写入副本。
use super::output::{is_link, new_directory, release_root, Output};
use super::{
    check_reserved_ids, project_parent, same_location, ProjectManifest, ProjectSession,
    PROJECT_CONFLICT, PROJECT_FILE,
};
use crate::{check_bytes, checked_document_bytes, Result, StoreError, SAVE_DIR};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use xgc_base::path::is_source_asset;
use xgc_world::WorldData;

/// 发布归属由已解析的清单位置确定。最近列表也可只检查归属，无需打开场景或加载组件。
pub fn containing_release(manifest_path: &Path) -> Option<&Path> {
    project_parent(manifest_path)
        .ancestors()
        .skip(1)
        .find(|dir| release_root(dir))
}

/// 确认时对照整份清单，包括当前草稿和文件内容。同长度替换不能混入已审核的副本。
#[derive(Debug, PartialEq, Eq)]
pub struct CopyReview {
    requested: PathBuf,
    source: PathBuf,
    destination: PathBuf,
    scene: String,
    // 冲突恢复时只在新工程写入编辑草稿。确认仍要逐字节复核预览过的外部版本。
    external_scene: Option<Vec<u8>>,
    game_id: xgc_base::GameId,
    items: BTreeMap<PathBuf, Item>,
}
#[derive(Debug, PartialEq, Eq)]
struct Item {
    kind: CopyKind,
    bytes: u64,
    hash: Option<blake3::Hash>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyKind {
    File,
    Draft,
    Manifest,
    Folder,
    Skip,
}

impl Item {
    fn marker(kind: CopyKind) -> Self {
        Self {
            kind,
            bytes: 0,
            hash: None,
        }
    }
    fn data(kind: CopyKind, bytes: &[u8]) -> Self {
        Self {
            kind,
            bytes: bytes.len() as u64,
            hash: Some(blake3::hash(bytes)),
        }
    }
    fn file(path: &Path) -> Result<Self> {
        let mut hasher = blake3::Hasher::new();
        hasher.update_reader(File::open(path)?)?;
        Ok(Self {
            kind: CopyKind::File,
            bytes: hasher.count(),
            hash: Some(hasher.finalize()),
        })
    }
}

impl CopyReview {
    pub fn destination(&self) -> &Path {
        &self.destination
    }
    pub fn scene_conflict(&self) -> bool {
        self.external_scene.is_some()
    }

    fn baseline<'a>(&'a self, original: &'a [u8]) -> &'a [u8] {
        self.external_scene.as_deref().unwrap_or(original)
    }

    pub fn game_id(&self) -> &xgc_base::GameId {
        &self.game_id
    }
    pub fn entries(&self) -> impl ExactSizeIterator<Item = (&Path, CopyKind, u64)> {
        self.items
            .iter()
            .map(|(path, item)| (path.as_path(), item.kind, item.bytes))
    }
    pub fn bytes(&self) -> u64 {
        self.items
            .values()
            .fold(0u64, |sum, item| sum.saturating_add(item.bytes))
    }
}

impl ProjectSession {
    /// 不创建目标、锁文件或恢复挂起事务。新游戏 ID 只在清单最后发布时生效。
    pub fn review_copy(
        &self,
        destination: &Path,
        scene: &str,
        path: &Path,
        original: &[u8],
        draft: Option<&WorldData>,
    ) -> Result<CopyReview> {
        let destination = destination.to_owned();
        let current = self.checked_authoring_manifest()?;
        let mut review = CopyReview {
            destination: new_directory(&destination)?,
            requested: destination,
            source: project_parent(&self.manifest_path).to_owned(),
            game_id: xgc_base::GameId::generate()?,
            scene: scene.to_owned(),
            external_scene: None,
            items: BTreeMap::new(),
        };
        if review.destination.try_exists()? {
            return Err(StoreError::Format("目标已存在，请换一个新文件夹".into()));
        }
        let files = self.copy_files(&current.manifest, path, draft, &review)?;
        let disk = fs::read(&files.active)?;
        if disk != original {
            if draft.is_none() {
                return Err(changed());
            }
            review.external_scene = Some(disk);
        }
        files.collect(&review.source, Path::new(""), &mut review.items)?;
        files.verify(&review.items)?;
        Ok(review)
    }

    fn copy_files(
        &self,
        current: &ProjectManifest,
        path: &Path,
        draft: Option<&WorldData>,
        review: &CopyReview,
    ) -> Result<Files> {
        self.check_configuration(current)?;
        let active = self.current_scene_path(current, &review.scene, path)?;
        let replacement = draft
            .map(|data| {
                check_reserved_ids(data, current, "场景")?;
                checked_document_bytes("world", data)
            })
            .transpose()?;
        let mut manifest = current.clone();
        manifest.game_id = review.game_id.clone();
        Files::new(&manifest, active, replacement)
    }

    /// 持锁后先重新查登记与完整目录。只有预览仍然准确才能创建新目录。
    pub fn copy_project(
        &self,
        review: &CopyReview,
        scene: &str,
        path: &Path,
        original: &[u8],
        draft: Option<&WorldData>,
    ) -> Result<PathBuf> {
        let source = project_parent(&self.manifest_path);
        if review.scene != scene
            || review.source != source
            || new_directory(&review.requested)? != review.destination
        {
            return Err(changed());
        }
        let (_lock, current) = self.lock_current_project()?;
        let files = self.copy_files(&current.manifest, path, draft, review)?;
        check_bytes(
            &files.active,
            review.baseline(original),
            "当前场景已被外部修改，请重新打开场景",
        )?;
        let mut items = BTreeMap::new();
        files.collect(source, Path::new(""), &mut items)?;
        files.verify(&items)?;
        if items != review.items {
            return Err(changed());
        }
        let mut output = Output::create(review.destination.clone())?;
        for (rel, item) in items {
            match item.kind {
                CopyKind::Skip | CopyKind::Manifest => continue,
                CopyKind::Folder => output.directory(&rel)?,
                CopyKind::Draft => output
                    .file(&rel)?
                    .write_all(files.draft.as_ref().expect("草稿项有对应的序列化内容"))?,
                CopyKind::File => {
                    let path = source.join(&rel);
                    // 查目录与复制间可能发生替换。拒绝重定向，并复核实际复制到目标的内容。
                    if is_link(&fs::symlink_metadata(&path)?)
                        || !same_location(&path, &path.canonicalize()?)
                    {
                        return Err(changed());
                    }
                    io::copy(&mut File::open(path)?, &mut output.file(&rel)?)?;
                    if Item::file(&output.root.join(&rel))? != item {
                        return Err(changed());
                    }
                }
            }
        }
        let copied = output
            .root
            .join(current.manifest.normalized("场景", scene)?);
        check_bytes(
            &copied,
            files.draft.as_deref().unwrap_or(original),
            "复制过程中当前场景发生变化",
        )?;
        check_bytes(&self.manifest_path, &current.bytes, PROJECT_CONFLICT)?;
        check_bytes(
            &files.active,
            review.baseline(original),
            "当前场景已被外部修改，请重新打开场景",
        )?;
        // 清单是完成标记。回读每个场景及插件登记后才交给编辑器。
        output
            .file(Path::new(PROJECT_FILE))?
            .write_all(&files.manifest)?;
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
fn changed() -> StoreError {
    StoreError::Format("工程或草稿已变化，请重新核对副本".into())
}

struct Files {
    active: PathBuf,
    draft: Option<Vec<u8>>,
    manifest: Vec<u8>,
    required: BTreeSet<PathBuf>,
    content: Vec<PathBuf>,
}

impl Files {
    fn new(manifest: &ProjectManifest, active: PathBuf, draft: Option<Vec<u8>>) -> Result<Self> {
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
            draft,
            manifest: super::manifest_text(manifest)?.into_bytes(),
            required,
            content,
        })
    }

    fn verify(&self, items: &BTreeMap<PathBuf, Item>) -> Result<()> {
        for rel in &self.required {
            if !items.iter().any(|(p, item)| {
                same_location(p, rel) && matches!(item.kind, CopyKind::File | CopyKind::Draft)
            }) {
                return Err(StoreError::Format(format!(
                    "未复制到登记文件：{}",
                    rel.display()
                )));
            }
        }
        Ok(())
    }

    fn collect(&self, root: &Path, dir: &Path, items: &mut BTreeMap<PathBuf, Item>) -> Result<()> {
        for entry in fs::read_dir(root.join(dir))? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| StoreError::Format("文件名无法表示为 UTF-8".into()))?;
            let rel = dir.join(name);
            if dir.as_os_str().is_empty() {
                if name == super::PROJECT_LOCK {
                    continue;
                }
                if name == PROJECT_FILE {
                    items.insert(rel, Item::data(CopyKind::Manifest, &self.manifest));
                    continue;
                }
            }
            // 不带走版本控制、自动保存、工程锁、授权、玩家存档和构建产物。
            if name.starts_with('.')
                || (dir.as_os_str().is_empty()
                    && [SAVE_DIR, "target", "dist", "project.xgc.in", "files.txt"]
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(name)))
            {
                items.insert(rel, Item::marker(CopyKind::Skip));
                continue;
            }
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
                    items.insert(rel.clone(), Item::marker(CopyKind::Folder));
                }
                self.collect(root, &rel, items)?;
            } else if same_location(&entry.path(), &self.active) {
                let item = if let Some(bytes) = &self.draft {
                    Item::data(CopyKind::Draft, bytes)
                } else {
                    Item::file(&entry.path())?
                };
                items.insert(rel, item);
            } else if content
                || is_source_asset(name)
                || (dir.as_os_str().is_empty()
                    && matches!(name, "export.windows.json" | "PROJECT-LICENSES.txt"))
                || self.required.iter().any(|p| same_location(p, &rel))
            {
                items.insert(rel, Item::file(&entry.path())?);
            } else {
                items.insert(rel, Item::marker(CopyKind::Skip));
            }
        }
        Ok(())
    }
}
