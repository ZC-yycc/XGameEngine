//! 编辑器仅在共享资产事务成功后切换草稿及撤销历史。

use xgc_host::prefab::PrefabApply;

use crate::{EditorState, HistoryEntry};

impl EditorState {
    pub fn apply_selected_prefab(&mut self) -> Result<usize, String> {
        let plan = self.plan_selected_prefab()?;
        self.commit_prefab(plan)
    }

    pub(crate) fn plan_selected_prefab(&self) -> Result<PrefabApply, String> {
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

    pub(crate) fn commit_prefab(&mut self, plan: PrefabApply) -> Result<usize, String> {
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
