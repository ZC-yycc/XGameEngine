//! 编辑器撤销历史。字段事务只记录其影响的实体，结构编辑与显式检查点记录整个世界。

use xgc_world::{Command, EntityData, Plan, World, WorldData};

use crate::EditorState;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(super) enum HistoryEntry {
    World(WorldData),
    Entity { revision: u64, data: EntityData },
}

impl HistoryEntry {
    pub(super) fn entities_mut(&mut self) -> &mut [EntityData] {
        match self {
            Self::World(snapshot) => &mut snapshot.entities,
            Self::Entity { data, .. } => std::slice::from_mut(data),
        }
    }

    fn restore(&self, world: &mut World) -> Result<Self, String> {
        match self {
            Self::World(snapshot) => {
                let mut restored = world.empty_with_same_components();
                restored.restore_world_data(snapshot)?;
                let inverse = Self::World(world.world_data());
                *world = restored;
                Ok(inverse)
            }
            Self::Entity { revision, data } => {
                let current_revision = world.revision();
                let data = world.restore_entity_history(data, *revision)?;
                Ok(Self::Entity {
                    revision: current_revision,
                    data,
                })
            }
        }
    }

    fn materialize(&mut self, world: &World) {
        if let Self::Entity { revision, data } = self {
            let mut snapshot = world.world_data();
            let index = snapshot
                .entities
                .binary_search_by_key(&data.id, |entity| entity.id)
                .expect("Field history target must exist in the current world");
            snapshot.entities[index] = data.clone();
            snapshot.revision = *revision;
            *self = Self::World(snapshot);
        }
    }
}

impl EditorState {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(super) fn mark_saved(&mut self) {
        self.saved_at = Some(self.undo.len());
        self.checkpoint_pending = false;
    }

    /// Gizmo 起手时请求分组，第一次真正提交前再取快照。空手势不能截断重做分支。
    pub fn checkpoint(&mut self) {
        if !self.is_playing() {
            self.checkpoint_pending = true;
        }
    }

    pub(super) fn record_undo(&mut self, snapshot: WorldData) {
        self.record_history(HistoryEntry::World(snapshot));
    }

    pub(super) fn apply_edit_plan(&mut self, plan: &Plan) -> Result<(), String> {
        if !plan.is_valid() {
            return self.apply_plan(plan);
        }
        let revision = self.world.revision();
        let before = match plan.commands.as_slice() {
            [Command::SetField { entity, .. }] if !self.checkpoint_pending => {
                let data = self
                    .world
                    .entity_data(*entity)
                    .ok_or_else(|| format!("Entity {entity} does not exist"))?;
                HistoryEntry::Entity { revision, data }
            }
            _ => HistoryEntry::World(self.world.world_data()),
        };
        self.apply_plan(plan)?;
        self.record_history(before);
        Ok(())
    }

    fn record_history(&mut self, before: HistoryEntry) {
        // 撤销后再编辑，原保存点可能在即将丢弃的重做分支上。
        if self.saved_at.is_some_and(|step| step > self.undo.len()) {
            self.saved_at = None;
        }
        self.checkpoint_pending = false;
        if !self.redo.is_empty() {
            self.history_branch = self.history_branch.wrapping_add(1);
            self.redo.clear();
        }
        self.undo.push(before);
        if self.undo.len() > 64 {
            self.undo.remove(0);
            self.saved_at = self.saved_at.and_then(|step| step.checked_sub(1));
        }
    }

    pub(super) fn apply_gesture_plan(&mut self, plan: &Plan) -> Result<(), String> {
        let before = self.prepare_untracked_edit();
        self.apply_plan(plan)?;
        if let Some(before) = before {
            self.record_undo(before);
        }
        Ok(())
    }

    pub(super) fn prepare_untracked_edit(&mut self) -> Option<WorldData> {
        // 拖动的后续帧并入同一步。不能越过保存点或重做分叉合并，否则保存内容无法恢复。
        if self.checkpoint_pending || !self.is_dirty() || self.can_redo() || !self.can_undo() {
            return Some(self.world.world_data());
        }
        // 直接写入可能同时改变其他实体，补齐之前记录的单实体快照。
        if let Some(entry) = self.undo.last_mut() {
            entry.materialize(&self.world);
        }
        None
    }

    pub fn undo(&mut self) -> Result<bool, String> {
        if self.play.is_some() {
            return Err("Stop Play before undoing edits".to_string());
        }
        let restored = Self::move_history(&mut self.world, &mut self.undo, &mut self.redo)?;
        self.history_restored(restored);
        Ok(restored)
    }

    pub fn redo(&mut self) -> Result<bool, String> {
        if self.play.is_some() {
            return Err("Stop Play before redoing edits".to_string());
        }
        let restored = Self::move_history(&mut self.world, &mut self.redo, &mut self.undo)?;
        self.history_restored(restored);
        Ok(restored)
    }

    fn move_history(
        world: &mut World,
        from: &mut Vec<HistoryEntry>,
        to: &mut Vec<HistoryEntry>,
    ) -> Result<bool, String> {
        let Some(entry) = from.last() else {
            return Ok(false);
        };
        let inverse = entry
            .restore(world)
            .map_err(|err| format!("Cannot restore edit history. {err}"))?;
        from.pop();
        to.push(inverse);
        Ok(true)
    }

    fn history_restored(&mut self, restored: bool) {
        if restored {
            if self.selected.is_some_and(|id| self.world.key(id).is_none()) {
                self.selected = None;
            }
            if self.group.iter().any(|&id| self.world.key(id).is_none()) {
                self.group.clear();
            }
            self.checkpoint_pending = false;
        }
    }
}
