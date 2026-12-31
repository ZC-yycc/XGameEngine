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

    pub fn create(state: &EditorState) -> Result<Self, String> {
        let plan = state.prepare_prefab()?;
        let selection = Selection::capture(state).ok_or("No entity selected")?;
        let world = state.world();
        let root = world.prefab_root(selection.entity)?;
        let key = world.key(root).ok_or("Missing instance root")?;
        Ok(Self {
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

    pub fn commit(self, state: &mut EditorState) -> Result<usize, String> {
        // 额外核对完整草稿，不能在确认时重新生成影响范围不同的计划。
        if !self.current(state) || state.world().world_data() != self.draft {
            return Err("Scene, selection or draft changed. Preview again.".into());
        }
        if self.plan.changes().is_empty() {
            return Err("No changes to apply.".into());
        }
        state.commit_prefab(self.plan)
    }
}

use crate::{EditorState, HistoryEntry};

impl EditorState {
    pub fn apply_selected_prefab(&mut self) -> Result<usize, String> {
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
