//! 离开草稿的决定只作用于发起审核的编辑世界。试玩可以继续推进，不能把模拟值写回场景。
use super::changes::{authored, normalize};
use super::{project::ProjectRequest, LeaveScene};
use crate::{authoring::SceneToken, resource_ops::Usage, EditorState};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Default)]
pub struct Summary {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    pub environment: bool,
    pub available: bool,
}

impl Summary {
    pub fn collect(state: &EditorState) -> Self {
        let Some(file) = &state.file else {
            return Self {
                added: state.world.world_data().entities.len(),
                ..Default::default()
            };
        };
        let Some(saved) = normalize(state, &file.bytes) else {
            return Self::default();
        };
        let draft = authored(state.world.world_data());
        let mut summary = Self {
            available: true,
            environment: saved.environment != draft.environment,
            ..Default::default()
        };
        let mut before: BTreeMap<_, _> = saved
            .entities
            .into_iter()
            .map(|e| (e.id, e.components))
            .collect();
        for entity in draft.entities {
            if let Some(old) = before.remove(&entity.id) {
                if old != entity.components {
                    summary.changed += 1;
                }
            } else {
                summary.added += 1;
            }
        }
        summary.removed = before.len();
        summary
    }
}
pub(super) enum SaveTarget<'a> {
    Current,
    New(&'a Path),
}

pub enum Destination {
    Stay,
    Scene(String, Option<Box<Usage>>),
    Switch(ProjectRequest),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Save,
    Copy,
    Discard,
    Cancel,
}

pub enum Outcome {
    Cancel,
    File(FileRequest),
    ProjectCopy(super::copy::Action),
    Done,
    Close,
}

pub(super) struct Draft {
    scene: SceneToken,
    file: Option<PathBuf>,
    context: Arc<()>,
    revision: u64,
    dirty: bool,
    playing: bool,
}

impl Draft {
    pub(super) fn capture(state: &EditorState) -> Self {
        Self {
            scene: state.scene_context.clone(),
            file: state.path().map(Path::to_owned),
            context: state.edit_context.clone(),
            revision: state.world.revision(),
            dirty: state.is_dirty(),
            playing: state.is_playing(),
        }
    }
    fn same_document(&self, state: &EditorState) -> bool {
        self.scene.check(state).is_ok() && state.path() == self.file.as_deref()
    }
    pub(super) fn current(&self, state: &EditorState) -> bool {
        self.same_document(state)
            && Arc::ptr_eq(&self.context, &state.edit_context)
            && self.revision == state.world.revision()
            && self.dirty == state.is_dirty()
            && self.playing == state.is_playing()
    }
}

const STALE: &str = "Draft changed. Cancel and review the current scene again.";

/// 离开确认和另存场景共用当前操作。取消只保留本场景的输入路径。
#[derive(Default)]
pub(crate) struct Session {
    current: Option<Arc<()>>,
    path: PathBuf,
}

impl Session {
    fn issue(&mut self) -> Arc<()> {
        let key = Arc::new(());
        self.current = Some(key.clone());
        key
    }

    fn accepts(&self, key: &Arc<()>) -> bool {
        self.current
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, key))
    }

    pub(crate) fn interrupt(&mut self) {
        self.current = None;
    }
}

pub struct Review {
    destination: Destination,
    pub summary: Summary,
    key: Arc<()>,
    draft: Draft,
}

impl Review {
    pub fn new(destination: Destination, state: &mut EditorState) -> Self {
        state.placement.interrupt();
        state.project_copy = None;
        // 关窗先结束预制体复核。取消退出只能返回编辑，不能重新授权先前的写回。
        if matches!(destination, Destination::Close) {
            state.prefab_review = None;
        }
        Self {
            destination,
            summary: Summary::collect(state),
            key: state.leave.issue(),
            draft: Draft::capture(state),
        }
    }

    pub fn destination(&self) -> &Destination {
        &self.destination
    }

    pub fn current(&self, state: &EditorState) -> bool {
        state.leave.accepts(&self.key)
            && !matches!(&self.destination, Destination::Switch(request) if !request.current())
            && state.ensure_can_leave().is_ok()
            && self.draft.current(state)
    }

    pub fn decide(&mut self, state: &mut EditorState, choice: Choice) -> Result<Outcome, String> {
        if !state.leave.accepts(&self.key) {
            return Err(STALE.into());
        }
        if choice == Choice::Cancel {
            state.leave.interrupt();
            return Ok(Outcome::Cancel);
        }
        state.ensure_can_leave()?;
        if !self.current(state) {
            return Err(STALE.into());
        }
        if choice == Choice::Copy {
            if state.path().is_none() || !state.is_dirty() || state.is_playing() {
                return Err("No draft is available for recovery.".into());
            }
            // 恢复副本只打开相应的工作页，不继承之前的退出或切场。
            return state.request_save_as();
        }
        let save = choice == Choice::Save;
        if !save && matches!(self.destination, Destination::Stay) {
            return Err("Cannot discard a failed save.".into());
        }
        if save && state.is_playing() {
            if !matches!(self.destination, Destination::Close | Destination::Stay) {
                return Err("Stop Play before switching.".into());
            }
            state.stop();
            // 保存失败后仍能重试或另存当前草稿。
            self.draft = Draft::capture(state);
        }
        if save && state.path().is_none() {
            // 在本次决定内交给保存页。窗口晚一帧出现也不能重新采集已经变化的草稿。
            let destination = std::mem::replace(&mut self.destination, Destination::Stay);
            return Ok(Outcome::File(FileRequest::begin(state, destination)));
        }
        match &self.destination {
            Destination::Scene(path, row) => state.replace_scene(
                path,
                if save {
                    LeaveScene::Save
                } else {
                    LeaveScene::Discard
                },
                row.as_deref(),
            )?,
            Destination::Switch(request) => {
                request.execute(state, save.then_some(SaveTarget::Current))?
            }
            Destination::Close | Destination::Stay if save => state.save()?,
            _ => {}
        }
        state.leave.interrupt();
        Ok(if matches!(self.destination, Destination::Close) {
            Outcome::Close
        } else {
            Outcome::Done
        })
    }
}

struct Intent {
    draft: Draft,
    destination: Destination,
}

/// 路径只属于当前文档。离开的目标随首次确认传递，编辑路径不重新授权离开。
#[derive(Clone)]
pub struct FileRequest {
    key: Arc<()>,
    intent: Arc<Intent>,
}

impl EditorState {
    pub fn request_save_as(&mut self) -> Result<Outcome, String> {
        if self.project_root().is_some() {
            self.open_project_copy().map(Outcome::ProjectCopy)
        } else {
            self.open_scene_file().map(Outcome::File)
        }
    }

    pub fn open_scene_file(&mut self) -> Result<FileRequest, String> {
        self.ensure_can_leave()?;
        if self.project_root().is_some() || self.is_playing() {
            return Err("Stop Play and open a standalone scene first.".into());
        }
        Ok(FileRequest::begin(self, Destination::Stay))
    }
}

impl FileRequest {
    fn begin(state: &mut EditorState, destination: Destination) -> Self {
        Self {
            key: state.leave.issue(),
            intent: Arc::new(Intent {
                draft: Draft::capture(state),
                destination,
            }),
        }
    }

    pub fn destination(&self) -> &Destination {
        &self.intent.destination
    }

    pub fn path<'a>(&self, state: &'a EditorState) -> Result<&'a Path, &'static str> {
        if !state.leave.accepts(&self.key) || !self.intent.draft.same_document(state) {
            return Err(STALE);
        }
        Ok(&state.leave.path)
    }

    pub fn set_path(&self, state: &mut EditorState, path: PathBuf) -> Result<Self, &'static str> {
        self.path(state)?;
        state.leave.path = path;
        Ok(Self {
            key: state.leave.issue(),
            intent: self.intent.clone(),
        })
    }

    pub fn cancel(&self, state: &mut EditorState) -> Result<(), &'static str> {
        self.path(state)?;
        state.leave.interrupt();
        Ok(())
    }

    pub fn save(&self, state: &mut EditorState) -> Result<Outcome, &'static str> {
        state.ensure_can_leave()?;
        let path = self.path(state)?.to_owned();
        // 工作页可以跨普通编辑保留路径。带离开意图时不能悄悄换掉获准离开的草稿。
        if !matches!(self.destination(), Destination::Stay) && !self.intent.draft.current(state) {
            return Err(STALE);
        }
        if state.project_root().is_some() || state.is_playing() {
            return Err("Stop Play and open a standalone scene first.");
        }
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
            || !path.is_absolute()
        {
            return Err("Enter an absolute file path ending in .json");
        }
        if path.try_exists().unwrap_or(true) {
            return Err("Choose a new path. The file may already exist.");
        }
        match self.destination() {
            Destination::Switch(request) => {
                if !request.current() {
                    return Err(STALE);
                }
                request.check_first_file(&path)?;
                request
                    .execute(state, Some(SaveTarget::New(&path)))
                    .map_err(|_| "Could not switch projects. Check the project and scene paths.")?;
            }
            Destination::Stay | Destination::Close => state.save_as(path).map_err(|_| {
                "Could not create the scene. Check the path and folder permissions."
            })?,
            Destination::Scene(..) => return Err("Scene switching requires a project."),
        }
        Ok(if matches!(self.destination(), Destination::Close) {
            Outcome::Close
        } else {
            Outcome::Done
        })
    }
}
impl EditorState {
    pub(super) fn save_draft(&mut self, target: SaveTarget<'_>) -> Result<(), String> {
        match target {
            SaveTarget::Current => self.save(),
            SaveTarget::New(path) => self.save_as(path),
        }
    }
}
