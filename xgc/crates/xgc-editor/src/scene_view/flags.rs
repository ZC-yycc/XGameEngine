//! 场景可见性与拾取只影响编辑器。由完整层级推导继承状态，折叠和搜索不参与计算。
use std::collections::HashSet;
use xgc_base::EntityId;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Column {
    Visibility,
    Picking,
}

#[derive(Default, Clone)]
struct BranchMask {
    local: HashSet<EntityId>,
    affected: HashSet<EntityId>,
}
impl BranchMask {
    fn rebuild(&mut self, rows: &[(EntityId, usize, bool)]) {
        self.affected.clear();
        if self.local.is_empty() {
            return;
        }
        let mut below = usize::MAX;
        for &(id, depth, _) in rows {
            if depth <= below {
                below = if self.local.contains(&id) {
                    depth
                } else {
                    usize::MAX
                };
            }
            if below != usize::MAX {
                self.affected.insert(id);
            }
        }
        self.local.retain(|id| self.affected.contains(id));
    }
}

#[derive(Default)]
pub(crate) struct SceneFlags {
    masks: [BranchMask; 2],
    edit: Option<[BranchMask; 2]>,
}

impl SceneFlags {
    /// 第一次进入 Play 继承编辑开关。试玩换场时隔离同号对象，退出恢复原开关。
    pub(crate) fn switch_scene(&mut self, playing: bool) {
        if !playing {
            self.masks = self.edit.take().unwrap_or_default();
        } else if self.edit.is_none() {
            self.edit = Some(self.masks.clone());
        } else {
            self.masks = Default::default();
        }
    }

    pub(crate) fn rebuild(&mut self, rows: &[(EntityId, usize, bool)]) {
        for mask in &mut self.masks {
            mask.rebuild(rows);
        }
    }

    pub(crate) fn toggle(&mut self, id: EntityId, col: Column, rows: &[(EntityId, usize, bool)]) {
        let mask = &mut self.masks[col as usize];
        if !mask.local.remove(&id) {
            mask.local.insert(id);
        }
        mask.rebuild(rows);
    }

    pub(crate) fn reset(&mut self, col: Column) {
        self.masks[col as usize] = BranchMask::default();
    }

    pub(crate) fn any(&self, col: Column) -> bool {
        !self.masks[col as usize].local.is_empty()
    }

    pub(crate) fn needs_sync(&self) -> bool {
        self.edit.is_some() || self.any(Column::Visibility) || self.any(Column::Picking)
    }

    pub(crate) fn affected(&self, col: Column, id: EntityId) -> bool {
        self.masks[col as usize].affected.contains(&id)
    }

    pub(crate) fn inherited(&self, col: Column, id: EntityId) -> bool {
        self.affected(col, id) && !self.masks[col as usize].local.contains(&id)
    }

    pub(crate) fn hidden(&self) -> &HashSet<EntityId> {
        &self.masks[Column::Visibility as usize].affected
    }

    pub(crate) fn pickable(&self, id: EntityId) -> bool {
        !self.hidden().contains(&id) && !self.affected(Column::Picking, id)
    }
}
