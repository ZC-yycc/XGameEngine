//! 编辑器撤销历史。字段事务只记录其影响的实体，结构编辑与显式检查点记录整个世界。

use xgc_world::{Command, EntityData, Plan, World, WorldData};

use crate::EditorState;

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
                .expect("字段历史的目标应在当前世界中");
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

    /// 手动记录一个撤销点（Gizmo 拖拽开始时调用一次）。
    pub fn checkpoint(&mut self) {
        if self.play.is_none() {
            self.push_undo();
        }
    }

    pub(super) fn push_undo(&mut self) {
        self.record_undo(self.world.world_data());
    }

    pub(super) fn record_undo(&mut self, snapshot: WorldData) {
        self.record_history(HistoryEntry::World(snapshot));
    }

    pub(super) fn apply_field_plan(&mut self, plan: &Plan) -> Result<(), String> {
        if !plan.is_valid() {
            return self.apply_plan(plan);
        }
        let revision = self.world.revision();
        // 显式检查点与这次字段编辑可能重合，仍由记录入口去重。
        let at_checkpoint = matches!(
            self.undo.last(),
            Some(HistoryEntry::World(snapshot)) if snapshot.revision == revision
        );
        let before = match plan.commands.as_slice() {
            [Command::SetField { entity, .. }] if !at_checkpoint => {
                let data = self
                    .world
                    .entity_data(*entity)
                    .ok_or_else(|| format!("实体不存在：{entity}"))?;
                HistoryEntry::Entity { revision, data }
            }
            _ => HistoryEntry::World(self.world.world_data()),
        };
        self.apply_plan(plan)?;
        self.record_history(before);
        self.dirty = true;
        Ok(())
    }

    fn record_history(&mut self, before: HistoryEntry) {
        if let (HistoryEntry::World(before), Some(HistoryEntry::World(last))) =
            (&before, self.undo.last())
        {
            if before == last {
                return;
            }
        }
        self.undo.push(before);
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub(super) fn prepare_untracked_edit(&mut self) {
        // 直接写入可能同时改变其他实体。提前补齐相邻两步，就能让它们仍恢复原有完整状态。
        if let Some(entry) = self.undo.last_mut() {
            entry.materialize(&self.world);
        }
        if let Some(entry) = self.redo.last_mut() {
            entry.materialize(&self.world);
        }
    }

    pub fn undo(&mut self) -> Result<bool, String> {
        if self.play.is_some() {
            return Err("Play 期间不能撤销".to_string());
        }
        let restored = Self::move_history(&mut self.world, &mut self.undo, &mut self.redo)?;
        self.history_restored(restored);
        Ok(restored)
    }

    pub fn redo(&mut self) -> Result<bool, String> {
        if self.play.is_some() {
            return Err("Play 期间不能重做".to_string());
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
            .map_err(|err| format!("恢复历史失败：{err}"))?;
        from.pop();
        to.push(inverse);
        Ok(true)
    }

    fn history_restored(&mut self, restored: bool) {
        if restored {
            if self.selected.is_some_and(|id| self.world.key(id).is_none()) {
                self.selected = None;
            }
            self.dirty = true;
        }
    }
}
