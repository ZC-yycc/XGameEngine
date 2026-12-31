//! 父级变更和导航共用编辑状态，只在放下时规划和提交一次。
use crate::EditorState;
use std::sync::Arc;
use xgc_base::EntityId;
use xgc_world::{Parent, World};

#[derive(Clone)]
pub(crate) struct Moving {
    source: EntityId,
    selection: Vec<EntityId>,
    context: Arc<()>,
    epoch: u64,
    revision: u64,
}

impl Moving {
    pub(crate) fn begin(state: &EditorState, source: EntityId) -> Self {
        Self {
            source,
            selection: state.selection(),
            context: state.edit_context.clone(),
            epoch: state.world().hierarchy_epoch(),
            revision: state.world().revision(),
        }
    }

    /// 重选同号实体或撤销到相同修订时，先前手势不能恢复。只对完整选区提交。
    pub(crate) fn commit(
        self,
        state: &mut EditorState,
        target: Option<EntityId>,
        size: [u32; 2],
    ) -> Result<Option<EntityId>, String> {
        let world = state.world();
        if !Arc::ptr_eq(&self.context, &state.edit_context)
            || self.epoch != world.hierarchy_epoch()
            || self.revision != world.revision()
            || self.selection != state.selection()
        {
            return Err("Selection or hierarchy changed. Drag again.".into());
        }
        let selection = if self.selection.contains(&self.source) {
            self.selection
        } else {
            vec![self.source]
        };
        if !state.reparent(&selection, target, size)? {
            return Ok(None);
        }
        let first = selection[0];
        state.select_many(selection);
        Ok(Some(first))
    }
}

impl EditorState {
    /// 属性面板与拖动共用同一父级计划。只在拖动成功时由调用方更新选区。
    pub(crate) fn reparent(
        &mut self,
        selection: &[EntityId],
        target: Option<EntityId>,
        size: [u32; 2],
    ) -> Result<bool, String> {
        if self.is_playing() {
            return Err("Finish Play before changing parents".into());
        }
        let plan = self.world().plan_reparent(selection, target, size)?;
        if plan.is_empty() {
            return Ok(false);
        }
        self.apply_edit_plan(&plan)
            .map_err(|_| "Could not move the complete selection")?;
        Ok(true)
    }
}

struct Visit {
    child: EntityId,
    parent: EntityId,
    fields: String,
    generation: Option<u64>,
}

pub(crate) fn parent(world: &World, child: EntityId) -> Option<EntityId> {
    let id = world.get::<Parent>(world.key(child)?)?.entity;
    (id != child && world.key(id).is_some()).then_some(id)
}

#[derive(Default)]
pub(crate) struct ParentTrail {
    visits: Vec<Visit>,
}

impl ParentTrail {
    pub(crate) fn clear(&mut self) {
        self.visits.clear();
    }

    pub(crate) fn up(&mut self, state: &mut EditorState, fields: &mut String) -> bool {
        let Some(child) = state.selected() else {
            return false;
        };
        let Some(parent) = parent(state.world(), child) else {
            return false;
        };
        self.back_available(state);
        if self.visits.iter().any(|step| step.child == parent) {
            return false;
        }
        self.visits.push(Visit {
            child,
            parent,
            fields: std::mem::take(fields),
            generation: state.play_scene_generation(),
        });
        state.select(Some(parent));
        true
    }

    pub(crate) fn back(&mut self, state: &mut EditorState) -> Option<String> {
        if !self.back_available(state) {
            return None;
        }
        let visit = self.visits.pop()?;
        state.select(Some(visit.child));
        Some(visit.fields)
    }

    pub(crate) fn back_available(&mut self, state: &EditorState) -> bool {
        if self.visits.last().is_some_and(|visit| {
            visit.generation != state.play_scene_generation()
                || Some(visit.parent) != state.selected()
                || parent(state.world(), visit.child) != Some(visit.parent)
        }) {
            self.visits.clear();
        }
        !self.visits.is_empty()
    }
}
