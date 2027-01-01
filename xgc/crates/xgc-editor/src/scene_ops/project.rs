//! 打开、重定位或创建工程时重新验证目标。仅在验证成功后保存原场景，最后整体替换会话。
use super::draft::SaveTarget;
use crate::EditorState;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use xgc_base::GameId;
use xgc_store::ProjectSession;
use xgc_world::World;
mod collect;
mod location;
pub(super) use location::folder_label;
pub use location::Location;
pub(crate) use location::Opened;

pub type Preview = Result<(PathBuf, String), &'static str>;

pub fn creation_target(path: &Path, first: &str) -> Preview {
    use xgc_store::project::CreationIssue;
    if matches!(
        path.to_string_lossy().rsplit(['/', '\\']).next(),
        Some("" | "." | "..")
    ) {
        return Err("Enter the project name.");
    }
    ProjectSession::preview_creation(path, first).map_err(|err| match err {
        CreationIssue::Folder => {
            "Choose an existing parent outside projects and releases. Check the folder name."
        }
        CreationIssue::Occupied => {
            "Choose a new or empty folder. Links and existing files are protected."
        }
        CreationIssue::FirstScene => {
            "Enter a single scene name without folders or a prefab suffix."
        }
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Template {
    #[default]
    Empty,
    Demo,
    Collect,
}

impl Template {
    pub fn world(self) -> Result<World, String> {
        match self {
            Self::Empty => Ok(World::new()),
            Self::Demo => Ok(EditorState::demo().world),
            Self::Collect => collect::level(),
        }
    }

    pub fn assets(self) -> &'static [(&'static str, &'static [u8])] {
        match self {
            Self::Collect => collect::ASSETS,
            _ => &[],
        }
    }
}
/// 按下时只记录预览身份。即使字段被改回原值，也不能重新授权旧操作。
#[derive(Clone, Default)]
pub struct Press(Arc<Mutex<bool>>);

impl Press {
    pub(super) fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(super) fn retire(&self) {
        if let Ok(mut retired) = self.0.lock() {
            *retired = true;
        }
    }
}

pub struct ProjectRequest {
    path: PathBuf,
    action: Action,
    press: Press,
}

#[derive(PartialEq, Eq)]
pub(super) enum Action {
    Open {
        replaced: Option<PathBuf>,
        identity: Box<Identity>,
    },
    Create {
        first: String,
        template: Template,
    },
}

fn project_kind(manifest: &Path) -> &'static str {
    let root = manifest.parent().unwrap_or(manifest);
    if xgc_store::project::containing_release(manifest).is_some() {
        "Build copy"
    } else if root.join("project.xgc.in").is_file() && root.join("files.txt").is_file() {
        "Source project"
    } else {
        "Standalone"
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    pub(super) file: PathBuf,
    pub(crate) game: GameId,
    pub(crate) location: Location,
    pub(crate) entry: String,
    world: String,
}

impl Identity {
    pub fn read(path: &Path) -> Result<Self, &'static str> {
        let path = if path.is_dir() {
            path.join("project.xgc")
        } else {
            path.to_owned()
        };
        let file = path.canonicalize().map_err(|_| "Missing")?;
        if file.file_name().is_none_or(|n| n != "project.xgc") {
            return Err("Invalid");
        }
        let data = xgc_store::load_project(&file).map_err(|_| "Invalid")?;
        Ok(Self {
            location: Location::read(&file, data.name),
            file,
            game: data.game_id,
            world: data
                .scene_catalog
                .find_scene(&data.scene_catalog.entry_scene)
                .ok()
                .flatten()
                .ok_or("Invalid")?
                .world
                .clone(),
            entry: data.scene_catalog.entry_scene,
        })
    }

    pub fn open(&self, path: &Path) -> Result<EditorState, String> {
        let next = EditorState::open(path).map_err(|_| {
            "Could not load the startup scene. Check the project and its dependencies."
        })?;
        let session = next
            .project
            .as_ref()
            .ok_or("Expected a project manifest.")?;
        let manifest = session.manifest();
        if self.game != manifest.game_id
            || next.project_location() != Some(&self.location)
            || self.entry != manifest.scene_catalog.entry_scene
            || self.world != session.entry_scene()
            || self.file != session.manifest_path()
        {
            return Err("Project changed. Cancel and review the location.".into());
        }
        Ok(next)
    }

    pub fn verify(&self, path: &Path) -> Result<(), String> {
        if Self::read(path).as_ref() != Ok(self) {
            return Err("Project changed. Refresh and review the location.".into());
        }
        Ok(())
    }
}

impl ProjectRequest {
    pub(super) fn new(path: PathBuf, action: Action, press: Press) -> Self {
        Self {
            path,
            action,
            press,
        }
    }

    pub(crate) fn open(path: PathBuf, replaced: Option<PathBuf>, identity: Identity) -> Self {
        Self::new(
            path,
            Action::Open {
                replaced,
                identity: Box::new(identity),
            },
            Press::default(),
        )
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn current(&self) -> bool {
        self.press.0.try_lock().is_ok_and(|retired| !*retired)
    }

    /// 独立场景先写文件，不能由它创建或占用接下来必须为空的新工程目录。
    pub(super) fn check_first_file(&self, scene: &Path) -> Result<(), &'static str> {
        if !matches!(self.action, Action::Create { .. }) {
            return Ok(());
        }
        const INVALID: &str = "Check the scene folder before saving.";
        let parent = scene
            .ancestors()
            .skip(1)
            .find(|path| path.is_dir())
            .ok_or(INVALID)?;
        let suffix = scene.strip_prefix(parent).map_err(|_| INVALID)?;
        if suffix
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(INVALID);
        }
        let file = parent.canonicalize().map_err(|_| INVALID)?.join(suffix);
        // 创建预览已经解析了目标的父目录。按目录分量比较，避免误挡同前缀的相邻目录。
        #[cfg(windows)]
        let overlaps = Path::new(&file.to_string_lossy().to_lowercase())
            .starts_with(self.path.to_string_lossy().to_lowercase());
        #[cfg(not(windows))]
        let overlaps = file.starts_with(&self.path);
        if overlaps {
            return Err("Save the standalone scene outside the new project folder.");
        }
        Ok(())
    }

    pub fn open_clean(&self, state: &mut EditorState) -> Result<(), String> {
        if state.is_dirty() {
            return Err("Review unsaved changes first.".into());
        }
        self.execute(state, None)
    }

    pub(super) fn execute(
        &self,
        state: &mut EditorState,
        save: Option<SaveTarget<'_>>,
    ) -> Result<(), String> {
        // 离开复核和首次另存可能持有同一请求。失败仍可重试，成功只允许一次。
        const STALE: &str = "Project request expired. Review the destination again.";
        let mut retired = self.press.0.try_lock().map_err(|_| STALE)?;
        if *retired {
            return Err(STALE.into());
        }
        state.ensure_can_leave()?;
        if state.is_playing() {
            return Err("Stop Play before switching projects".into());
        }
        let path = &self.path;
        let next = match &self.action {
            Action::Open { identity, replaced } => {
                // 失效项可能在定位期间恢复，不能把它的固定状态转交给另一个工程。
                if replaced
                    .as_ref()
                    .is_some_and(|old| old != path && Identity::read(old).is_ok())
                {
                    return Err(
                        "The original project is available again. Refresh Recent Projects.".into(),
                    );
                }
                identity.verify(path)?;
                if !path.is_dir() && path.file_name().is_none_or(|name| name != "project.xgc") {
                    return Err("Choose a project folder or project.xgc".into());
                }
                // 先验证目标。保存后重新打开，以免再次选择当前工程时载入旧草稿。
                let mut next = identity.open(path)?;
                if let Some(draft) = save {
                    state.save_draft(draft)?;
                    next = identity.open(path)?;
                }
                // 只有实际打开的会话才能替换点击时的历史项，不能再由界面补传路径。
                let open = next
                    .opened_project
                    .as_mut()
                    .ok_or("Expected a project manifest.")?;
                open.replaced = replaced.clone();
                next
            }
            Action::Create { first, template } => {
                // 不能因目标在确认期间被占用，先把原场景落盘。确认时还要核对解析后的父目录。
                if creation_target(path, first)?.0 != *path {
                    return Err("Folder changed. Review the new location.".into());
                }
                let world = template.world()?;
                if let Some(draft) = save {
                    state.save_draft(draft)?;
                }
                let project = ProjectSession::create(path, first, &world, template.assets())
                    .map_err(|_| {
                        "Could not create project. Check permissions and folder contents."
                    })?;
                EditorState::open(project.manifest_path())?
            }
        };
        *retired = true;
        *state = next;
        Ok(())
    }
}

/// 打开时保留的路径和插件摘要可能同时出现在另一个游戏中。只在操作边界读取现行清单。
pub(crate) fn current_manifest(
    project: &ProjectSession,
) -> Result<xgc_store::ProjectManifest, &'static str> {
    const CHANGED: &str = "Project changed on disk. Reopen it before continuing.";
    let path = project
        .manifest_path()
        .canonicalize()
        .map_err(|_| CHANGED)?;
    if !project.matches_manifest_path(&path) {
        return Err(CHANGED);
    }
    let current = xgc_store::load_project(&path).map_err(|_| CHANGED)?;
    if current.game_id != project.manifest().game_id {
        return Err(CHANGED);
    }
    Ok(current)
}

impl EditorState {
    /// 仅比对本次涉及的场景身份。独立修改入口、调整顺序或预留实体编号不应阻止作者保存。
    pub(crate) fn check_scene_binding(
        &self,
        destination: Option<&str>,
    ) -> Result<(), &'static str> {
        let Some(project) = &self.project else {
            return Ok(());
        };
        check_world_bindings(
            project,
            self.scene.as_deref().into_iter().chain(destination),
        )
    }
}

/// 编辑操作和脚本切场必须识别同一份登记。只在实际请求时读清单，不在固定步轮询。
pub(crate) fn check_world_bindings<'a>(
    project: &ProjectSession,
    worlds: impl IntoIterator<Item = &'a str>,
) -> Result<(), &'static str> {
    let current = current_manifest(project)?;
    for world in worlds {
        let original = project.manifest().scene_catalog.find_world(world);
        if original.is_none() || current.scene_catalog.find_world(world) != original {
            return Err("Scene registration changed. Reopen the project.");
        }
    }
    Ok(())
}
