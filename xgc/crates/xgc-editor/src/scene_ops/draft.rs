//! 离开草稿的决定只作用于发起审核的编辑世界。试玩可以继续推进，不能把模拟值写回场景。
use super::{project::ProjectRequest, LeaveScene};
use crate::{authoring::SceneToken, resource_ops::Usage, EditorState};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use xgc_reflect::Component;
use xgc_world::{ComponentData, GlobalTransform, Parent, Transform, World};

#[derive(Default)]
pub(crate) struct Summary {
    pub(crate) added: usize,
    pub(crate) changed: usize,
    pub(crate) removed: usize,
    pub(crate) environment: bool,
    pub(crate) available: bool,
}

impl Summary {
    pub(crate) fn collect(state: &EditorState) -> Self {
        let Some(file) = &state.file else {
            return Self {
                added: state.world.world_data().entities.len(),
                ..Default::default()
            };
        };
        let Ok(saved) = xgc_store::decode_world_json(&file.bytes) else {
            return Self::default();
        };
        // 按当前注册表加载文件快照，避免把反射字段的默认值算成作者修改。
        let mut base = state.project.as_ref().map_or_else(World::new, |session| {
            session.project_components().create_world()
        });
        if base.restore_world_data(&saved).is_err() {
            return Self::default();
        }
        xgc_sim::HierarchySystem::refresh_scene_globals(&mut base);
        let saved = base.world_data();
        let draft = state.world.world_data();
        let mut summary = Self {
            available: true,
            environment: saved.environment != draft.environment,
            ..Default::default()
        };
        // 父节点移动时会重算子树的全局矩阵。只比较直接编辑的组件，忽略行版本和排列顺序。
        let components = |mut data: Vec<ComponentData>| {
            let derived = data
                .iter()
                .any(|c| matches!(c.component, Transform::ID | Parent::ID));
            data.sort_unstable_by_key(|c| c.component);
            for component in &mut data {
                if derived && component.component == GlobalTransform::ID {
                    component.fields.clear();
                }
                component.fields.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            }
            data
        };
        let mut before: BTreeMap<_, _> = saved
            .entities
            .into_iter()
            .map(|e| (e.id, e.components))
            .collect();
        for entity in draft.entities {
            if let Some(old) = before.remove(&entity.id) {
                if components(old) != components(entity.components) {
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

pub(crate) enum Destination {
    Stay,
    Scene(String, Option<Box<Usage>>),
    Switch(ProjectRequest),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Save,
    Copy,
    Discard,
    Cancel,
}

pub(crate) enum Outcome {
    Cancel,
    Copy,
    FirstSave,
    Done,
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

pub(crate) struct Review {
    pub(crate) destination: Destination,
    pub(crate) summary: Summary,
    draft: Draft,
}

impl Review {
    pub(crate) fn new(destination: Destination, state: &EditorState) -> Self {
        Self {
            destination,
            summary: Summary::collect(state),
            draft: Draft::capture(state),
        }
    }

    pub(crate) fn current(&self, state: &EditorState) -> bool {
        self.draft.current(state)
    }

    pub(crate) fn decide(
        &mut self,
        state: &mut EditorState,
        choice: Choice,
    ) -> Result<Outcome, String> {
        if choice == Choice::Cancel {
            return Ok(Outcome::Cancel);
        }
        if !self.current(state) {
            return Err(STALE.into());
        }
        if choice == Choice::Copy {
            return if state.path().is_some() && state.is_dirty() && !state.is_playing() {
                Ok(Outcome::Copy)
            } else {
                Err("No draft is available for recovery.".into())
            };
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
            return Ok(Outcome::FirstSave);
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
        Ok(Outcome::Done)
    }
}

pub(crate) struct FileRequest {
    draft: Draft,
    pub(crate) destination: Destination,
}

impl FileRequest {
    pub(crate) fn new(state: &EditorState, destination: Destination) -> Self {
        Self {
            draft: Draft::capture(state),
            destination,
        }
    }

    pub(crate) fn same_document(&self, state: &EditorState) -> bool {
        self.draft.same_document(state)
    }

    pub(crate) fn save(&self, state: &mut EditorState, path: &Path) -> Result<(), &'static str> {
        // 工作页可以跨普通编辑保留路径。带离开意图时不能悄悄换掉获准离开的草稿。
        if !self.same_document(state)
            || (!matches!(self.destination, Destination::Stay) && !self.draft.current(state))
        {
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
        match &self.destination {
            Destination::Switch(request) => request
                .execute(state, Some(SaveTarget::New(path)))
                .map_err(|_| "Could not switch projects. Check the project and scene paths."),
            Destination::Stay | Destination::Close => state
                .save_as(path)
                .map_err(|_| "Could not create the scene. Check the path and folder permissions."),
            Destination::Scene(..) => Err("Scene switching requires a project."),
        }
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
