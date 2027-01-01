//! 编辑器仅在共享资产事务成功后切换草稿及撤销历史。

use std::{path::PathBuf, sync::Arc};
use xgc_base::EntityId;
use xgc_host::prefab::{PrefabApply, PrefabChange};
use xgc_world::{Parent, Transform, WorldData};

/// 工具栏跟随层级选择，与锁定的 Inspector 可以指向不同对象。
pub struct Selection {
    context: Arc<()>,
    pub(crate) entity: EntityId,
    revision: u64,
}

impl Selection {
    pub fn capture(state: &EditorState) -> Option<Self> {
        Some(Self {
            entity: state.selected()?,
            context: state.edit_context.clone(),
            revision: state.world().revision(),
        })
    }

    pub fn current(&self, state: &EditorState) -> bool {
        !state.is_playing()
            && Arc::ptr_eq(&self.context, &state.edit_context)
            && state.selected() == Some(self.entity)
            && state.world().revision() == self.revision
    }
}

pub struct Review {
    action: Action,
    plan: PrefabApply,
    pub(crate) selection: Selection,
    pub(crate) root: EntityId,
    pub(crate) placement: Option<Transform>,
    pub(crate) parent: Option<EntityId>,
    file: PathBuf,
    draft: WorldData,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Added,
    Removed,
    Changed,
}

impl Group {
    fn of(change: &PrefabChange) -> Self {
        match change {
            PrefabChange::Member { added, .. } | PrefabChange::Component { added, .. } => {
                if *added {
                    Self::Added
                } else {
                    Self::Removed
                }
            }
            PrefabChange::Field { .. } => Self::Changed,
        }
    }
}

impl Review {
    /// 确认写回前展示根实体在场景中的位置和父级，不能通过预览修改计划。
    pub fn scene_root(&self) -> (EntityId, Option<&Transform>, Option<EntityId>) {
        (self.root, self.placement.as_ref(), self.parent)
    }

    fn prepare(state: &EditorState) -> Result<Self, String> {
        let plan = state.prepare_prefab()?;
        let selection = Selection::capture(state).ok_or("No entity selected")?;
        let world = state.world();
        let root = world.prefab_root(selection.entity)?;
        let key = world.key(root).ok_or("Missing instance root")?;
        Ok(Self {
            action: Action(Arc::new(())),
            plan,
            selection,
            root,
            parent: world.get::<Parent>(key).map(|p| p.entity),
            placement: world.get::<Transform>(key).cloned(),
            file: state.path().ok_or("Save the scene first")?.to_owned(),
            draft: world.world_data(),
        })
    }

    pub fn plan(&self) -> &PrefabApply {
        &self.plan
    }

    pub fn changes(&self, group: Group) -> impl Iterator<Item = &PrefabChange> {
        self.plan
            .changes()
            .iter()
            .filter(move |change| Group::of(change) == group)
    }

    pub fn current(&self, state: &EditorState) -> bool {
        state.pending_rename().is_none()
            && self.selection.current(state)
            && state.path() == Some(&self.file)
    }

    pub fn action(&self) -> Action {
        Action(self.action.0.clone())
    }

    pub fn selected(&self) -> EntityId {
        self.selection.entity
    }

    pub fn blocked(&self, state: &EditorState) -> Option<&'static str> {
        if !self.current(state) {
            Some(STALE)
        } else if self.plan.changes().is_empty() {
            Some(EMPTY)
        } else {
            None
        }
    }
}

use crate::{EditorState, HistoryEntry};

/// 按下按钮时只取本次操作的标识。计划始终属于这个编辑会话，不能带到重开后的窗口。
pub struct Action(Arc<()>);

const EXPIRED: &str = "Prefab review changed. Reopen the review.";
const STALE: &str = "Scene, selection or draft changed. Preview again.";
const EMPTY: &str = "No changes to apply. Root placement stays in the scene.";

fn feedback(error: String) -> String {
    if error.is_ascii() {
        return error;
    }
    if error.contains("尚未恢复") {
        "Pending prefab transaction. Reopen the project to recover it."
    } else if error.contains("外部修改") || error.contains("已变") || error.contains("过期")
    {
        "Project files changed. Check the source and preview again."
    } else if error.contains("领号") {
        "Could not reserve source IDs. Refresh the project and preview again."
    } else if error.contains("变体") || error.contains("嵌套") {
        "Check variant overrides, nested prefabs and linked instances before retrying."
    } else {
        "Cannot apply this instance. Check the source, member links and file permissions."
    }
    .into()
}

impl Action {
    pub fn view<'a>(&self, state: &'a EditorState) -> Result<&'a Review, &'static str> {
        state
            .prefab_review()
            .filter(|review| Arc::ptr_eq(&review.action.0, &self.0))
            .ok_or(EXPIRED)
    }

    /// 切换页签不丢失预览。恢复时从原计划取得新操作，隐藏前排队的点击一律过期。
    pub fn hide(self, state: &mut EditorState) -> Result<(), &'static str> {
        self.view(state)?;
        state.prefab_review.as_mut().ok_or(EXPIRED)?.action = Action(Arc::new(()));
        Ok(())
    }

    pub fn close(self, state: &mut EditorState) -> Result<(), &'static str> {
        self.view(state)?;
        state.prefab_review = None;
        Ok(())
    }

    pub fn commit(self, state: &mut EditorState) -> Result<usize, String> {
        let review = self.view(state)?;
        if let Some(reason) = review.blocked(state) {
            return Err(reason.into());
        }
        // 完整快照只在提交前核对一次。文件冲突也消耗本次确认，不能按当前文件重做计划。
        if state.world().world_data() != review.draft {
            return Err(STALE.into());
        }
        let review = state.prefab_review.take().ok_or(EXPIRED)?;
        state.commit_prefab(review.plan).map_err(feedback)
    }
}

impl EditorState {
    pub fn prefab_review(&self) -> Option<&Review> {
        self.prefab_review.as_deref()
    }

    pub fn preview_prefab(&mut self) -> Result<Action, String> {
        // 上次方案在重新预览开始时就失效，读取失败也不能继续提交它。
        self.prefab_review = None;
        let review = Review::prepare(self).map_err(feedback)?;
        let action = review.action();
        self.prefab_review = Some(Box::new(review));
        Ok(action)
    }

    pub fn apply_selected_prefab(&mut self) -> Result<usize, String> {
        if self.prefab_review.is_some() {
            return Err("Confirm or close the current prefab review first.".into());
        }
        let plan = self.prepare_prefab()?;
        self.commit_prefab(plan)
    }

    fn prepare_prefab(&self) -> Result<PrefabApply, String> {
        self.ensure_name_ready()?;
        if self.is_playing() {
            return Err("Stop Play before applying prefabs".into());
        }
        let file = self
            .file
            .as_ref()
            .ok_or("Save the scene before applying a prefab")?;
        self.invalidate_prefab_sources();
        PrefabApply::prepare(
            self.project.as_ref(),
            self.scene.as_deref(),
            &file.path,
            &file.bytes,
            &self.world,
            self.selected.ok_or("No entity selected")?,
        )
    }

    fn commit_prefab(&mut self, plan: PrefabApply) -> Result<usize, String> {
        self.ensure_name_ready()?;
        if self.is_playing() {
            return Err("Stop Play before applying prefabs".into());
        }
        let mut history =
            (!plan.removed_sources().is_empty()).then(|| (self.undo.clone(), self.redo.clone()));
        let mut snapshots: Vec<_> = history
            .iter_mut()
            .flat_map(|(undo, redo)| undo.iter_mut().chain(redo))
            .map(HistoryEntry::entities_mut)
            .collect();
        // 字段写回可以只更新共享文件，世界修订号和层级都不变。冲突也要重新读取磁盘。
        self.invalidate_prefab_sources();
        let result = plan.commit(self.project.as_ref(), &self.world, &mut snapshots)?;
        self.file.as_mut().expect("Scene is already saved").bytes = result.scene_bytes;
        if let Some(world) = result.world {
            self.views.invalidate_hierarchy();
            let before = std::mem::replace(&mut self.world, world);
            if result.added.is_some() {
                self.record_undo(before.world_data());
            }
        }
        if let Some((undo, redo)) = history {
            // 登记场景和历史中的来源关联同步拆除。独立文件不参与该事务，旧保存点失效。
            if self.scene.is_none() {
                self.saved_at = None;
            }
            self.undo = undo;
            self.redo = redo;
        }
        Ok(result.members)
    }
}
