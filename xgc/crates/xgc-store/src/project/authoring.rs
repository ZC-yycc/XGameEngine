//! 新建工程和场景登记不经由通用清单保存覆盖别的会话。其他工程选项见 settings。
use super::{
    manifest_text,
    output::{is_link, new_directory, Output},
    project_parent, write_manifest, ProjectContent, ProjectManifest, ProjectSession, SceneCatalog,
    SceneFile, PROJECT_CONFLICT, PROJECT_FILE, PROJECT_FORMAT_VERSION,
};
use crate::{checked_document_bytes, create_document, Result, StoreError};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use xgc_base::path::{is_source_asset, normalize_project_relative};
use xgc_world::World;

fn scene_path(name: &str) -> Result<String> {
    let name = name.trim();
    let stem = name.strip_suffix(".json").unwrap_or(name);
    if stem.starts_with('.')
        || stem.contains(['/', '\\'])
        || normalize_project_relative(stem).as_deref() != Ok(stem)
        || stem.to_lowercase().ends_with(".prefab")
    {
        return Err(StoreError::Format(
            "请输入单个有效场景名，例如“跳台关”".into(),
        ));
    }
    Ok(format!("scenes/{stem}.json"))
}

/// 宿主根据失败位置给出就地提示，不解析错误文案。
#[derive(Debug, PartialEq, Eq)]
pub enum CreationIssue {
    Folder,
    Occupied,
    FirstScene,
}

impl ProjectSession {
    /// 输入表作为独立文本创建。登记到工程是另一项显式操作，不覆盖手写 RON。
    pub fn create_input_file(&self, name: &str, bytes: &[u8]) -> Result<String> {
        self.create_ron_source(name, ".ron", bytes)
    }

    /// 剪辑只允许写新文件，不能把模型导入源或别的剪辑当作草稿覆盖。
    pub fn create_transform_clip(&self, name: &str, bytes: &[u8]) -> Result<String> {
        self.create_ron_source(name, ".anim.ron", bytes)
    }

    fn create_ron_source(&self, name: &str, suffix: &str, bytes: &[u8]) -> Result<String> {
        let stem = name.strip_suffix(suffix).unwrap_or(name);
        if stem.starts_with('.')
            || stem.contains(['/', '\\'])
            || stem.trim() != stem
            || normalize_project_relative(stem).as_deref() != Ok(stem)
        {
            return Err(StoreError::Format("资产需要有效的单个文件名".into()));
        }
        let relative = format!("{stem}{suffix}");
        let (_lock, current) = self.lock_current_project()?;
        self.check_configuration(&current.manifest)?;
        let root = project_parent(&self.manifest_path);
        let path = root.join(&relative);
        let occupied =
            |p: &Path| !matches!(fs::symlink_metadata(p),Err(e) if e.kind()==ErrorKind::NotFound);
        let exists = || StoreError::Io(std::io::Error::from(ErrorKind::AlreadyExists));
        if occupied(&path) || occupied(&root.join(format!("{relative}.meta"))) {
            return Err(exists());
        }
        create_document(&path, bytes).map_err(|e| if occupied(&path) { exists() } else { e })?;
        Ok(relative)
    }

    /// 只读检查工程根和首场景，返回解析过的目标。提交仍须独占创建每个文件。
    pub fn preview_creation(
        root: &Path,
        first: &str,
    ) -> std::result::Result<(PathBuf, String), CreationIssue> {
        let root = new_directory(root).map_err(|_| CreationIssue::Folder)?;
        Output::check_empty(&root).map_err(|_| CreationIssue::Occupied)?;
        let path = scene_path(first).map_err(|_| CreationIssue::FirstScene)?;
        Ok((root, path))
    }

    // 另一窗口可以领号，但配置发生变化时不能用旧界面里的值覆盖新配置。
    pub(super) fn check_configuration(&self, current: &ProjectManifest) -> Result<()> {
        let mut expected = self.manifest.clone();
        expected.next_entity_id = current.next_entity_id;
        if expected != *current || current.next_entity_id < self.manifest.next_entity_id {
            return Err(StoreError::Format(PROJECT_CONFLICT.into()));
        }
        Ok(())
    }

    /// 只接受独立的新目录或空目录。工程名取自目录，首个世界只用内建组件。
    pub fn create(
        root: &Path,
        first: &str,
        world: &World,
        assets: &[(&str, &[u8])],
    ) -> Result<Self> {
        const INPUT: &str = "input.ron";
        let root = new_directory(root)?;
        let path = scene_path(first)?;
        let mut catalog = SceneCatalog::from_world_paths(&path, [&path]);
        catalog.build_order.push(path.clone());
        let manifest = ProjectManifest {
            format_version: PROJECT_FORMAT_VERSION,
            game_id: xgc_base::GameId::generate()?,
            name: root
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| StoreError::Format("无法读取工程名".into()))?
                .to_owned(),
            // 空世界从 0 计数，清单的第一个可分配编号至少为 1。
            next_entity_id: world.next_entity_id().raw().max(1),
            scene_catalog: catalog,
            content: ProjectContent {
                models: "Resources".into(),
                textures: "Resources".into(),
                audio: "Resources".into(),
                prefabs: "Prefabs".into(),
                scripts: "Scripts".into(),
                shaders: None,
            },
            native_plugins: vec![],
            search_paths: vec![],
            input: Some(INPUT.into()),
            render: Default::default(),
            quality: Default::default(),
            layers: Default::default(),
        };
        manifest.validate()?;
        let data = world.world_data();
        World::new()
            .restore_world_data(&data)
            .map_err(StoreError::Format)?;
        let bytes = checked_document_bytes("world", &data)?;
        let mut output = Output::empty(root)?;
        for dir in [
            &manifest.content.models,
            &manifest.content.prefabs,
            &manifest.content.scripts,
        ] {
            output.directory(Path::new(dir))?;
        }
        // 键位是作者可改的工程文件。和首个世界一起写入，失败时由 Output 回收。
        output
            .file(Path::new(INPUT))?
            .write_all(include_bytes!("input.ron"))?;
        // 模板只提供普通项目资产。与场景共用独占创建和失败清理，不在清单发布后补文件。
        for &(name, bytes) in assets {
            if normalize_project_relative(name).as_deref() != Ok(name) || !is_source_asset(name) {
                return Err(StoreError::Format(format!("新工程资产路径无效：{name}")));
            }
            output.file(Path::new(name))?.write_all(bytes)?;
        }
        output.file(Path::new(&path))?.write_all(&bytes)?;
        // 清单是完成标记。所需文件就绪后再独占发布。
        create_document(
            &output.root.join(PROJECT_FILE),
            manifest_text(&manifest)?.as_bytes(),
        )?;
        output.committed = true;
        Self::open(&output.root)
    }

    /// 只改显式入口和发布顺序。可同时在 scenes 下添加一个独立的空世界。
    pub fn edit_scenes(&mut self, entry: &str, order: &[String], add: Option<&str>) -> Result<()> {
        let (_lock, current) = self.lock_current_project()?;
        self.check_configuration(&current.manifest)?;
        let mut next = current.manifest;
        let catalog = &mut next.scene_catalog;
        catalog.entry_scene = entry.to_owned();
        catalog.build_order = order.to_vec();
        let added = add.map(scene_path).transpose()?;
        if let Some(path) = &added {
            catalog.files.push(SceneFile {
                scene: path.clone(),
                world: path.clone(),
            });
            catalog.build_order.push(path.clone());
        }
        next.validate()?;
        // 清单写入前复核已有世界的实际路径。新增名字不能指向场景目录外的文件。
        for file in &self.manifest.scene_catalog.files {
            self.canonical_scene_path(&file.world)?;
        }
        let mut created = None;
        if let Some(path) = added {
            let root = project_parent(&self.manifest_path);
            let dir = root.join("scenes");
            match fs::create_dir(&dir) {
                Ok(()) => {}
                Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err.into()),
            }
            let meta = fs::symlink_metadata(&dir)?;
            if is_link(&meta) || !meta.is_dir() || dir.join(PROJECT_FILE).try_exists()? {
                return Err(StoreError::Format("scenes 必须是工程内的普通目录".into()));
            }
            let path = root.join(path);
            let bytes = checked_document_bytes("world", &World::new().world_data())?;
            create_document(&path, &bytes)?;
            created = Some((path, bytes));
        }
        if let Err(err) = write_manifest(&self.manifest_path, &next, Some(&current.bytes)) {
            if let Some((path, bytes)) = created {
                // 外部程序若已接手文件，不能删除它的内容。
                if fs::read(&path).is_ok_and(|now| now == bytes) {
                    let _ = fs::remove_file(path);
                }
            }
            return Err(err);
        }
        self.manifest = next;
        Ok(())
    }
}

/// 让编辑器按失败阶段保留草稿并给出可执行的提示。
#[derive(Debug, PartialEq, Eq)]
pub enum ScriptIssue {
    Name,
    Project,
    Directory,
    Exists,
    Metadata,
    Write,
}

impl ProjectSession {
    /// 普通 Lua 源文件直接按相对路径引用，不接管同名遗留元数据。
    pub fn script_directory(&self) -> std::result::Result<String, ScriptIssue> {
        normalize_project_relative(&self.manifest.content.scripts)
            .map_err(|_| ScriptIssue::Directory)
    }

    pub fn script_path(&self, name: &str) -> std::result::Result<String, ScriptIssue> {
        let stem = name.strip_suffix(".lua").unwrap_or(name);
        if stem.starts_with('.')
            || stem.contains(['/', '\\'])
            || stem.trim() != stem
            || normalize_project_relative(stem).as_deref() != Ok(stem)
        {
            return Err(ScriptIssue::Name);
        }
        Ok(format!("{}/{stem}.lua", self.script_directory()?))
    }

    pub fn create_script(
        &self,
        name: &str,
        source: &str,
    ) -> std::result::Result<String, ScriptIssue> {
        let relative = self.script_path(name)?;
        let (_lock, current) = self
            .lock_current_project()
            .map_err(|_| ScriptIssue::Project)?;
        self.check_configuration(&current.manifest)
            .map_err(|_| ScriptIssue::Project)?;
        let root = project_parent(&self.manifest_path);
        // 逐层拒绝联接、符号链接与嵌套工程，不能沿未核对的中间目录继续写。
        let mut dir = root.to_owned();
        for part in self.script_directory()?.split('/') {
            dir.push(part);
            match fs::create_dir(&dir) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => return Err(ScriptIssue::Directory),
            }
            let meta = fs::symlink_metadata(&dir).map_err(|_| ScriptIssue::Directory)?;
            if is_link(&meta)
                || !meta.is_dir()
                || dir.join(PROJECT_FILE).try_exists().unwrap_or(true)
            {
                return Err(ScriptIssue::Directory);
            }
        }
        let file = root.join(&relative);
        let vacant =
            |p: &Path| matches!(fs::symlink_metadata(p),Err(e) if e.kind()==ErrorKind::NotFound);
        if !vacant(&file) {
            return Err(ScriptIssue::Exists);
        }
        if !vacant(&root.join(format!("{relative}.meta"))) {
            return Err(ScriptIssue::Metadata);
        }
        create_document(&file, source.as_bytes()).map_err(|_| {
            if vacant(&file) {
                ScriptIssue::Write
            } else {
                ScriptIssue::Exists
            }
        })?;
        Ok(relative)
    }
}
