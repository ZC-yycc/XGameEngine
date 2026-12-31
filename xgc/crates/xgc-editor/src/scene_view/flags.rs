//! 场景可见性与拾取只影响编辑器。由完整层级推导继承状态，折叠和搜索不参与计算。
use std::collections::HashSet;
use xgc_base::EntityId;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Column {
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

#[derive(Default, Clone)]
struct Masks {
    columns: [BranchMask; 2],
    isolation: BranchMask,
}

#[derive(Default)]
pub struct SceneFlags {
    active: Masks,
    edit: Option<Box<Masks>>,
}

impl SceneFlags {
    pub(crate) fn park(&mut self) {
        for mask in &mut self.active.columns {
            mask.affected = HashSet::new();
        }
        self.active.isolation.affected = HashSet::new();
    }

    /// 第一次进入 Play 继承编辑开关。试玩换场时隔离同号对象，退出恢复原开关。
    pub fn switch_scene(&mut self, playing: bool) {
        if !playing {
            self.active = self.edit.take().map(|m| *m).unwrap_or_default();
        } else if self.edit.is_none() {
            self.edit = Some(Box::new(self.active.clone()));
        } else {
            self.active = Default::default();
        }
    }

    pub fn rebuild(&mut self, rows: &[(EntityId, usize, bool)]) {
        self.active.isolation.rebuild(rows);
        self.rebuild_visibility(rows);
        self.active.columns[Column::Picking as usize].rebuild(rows);
    }

    fn rebuild_visibility(&mut self, rows: &[(EntityId, usize, bool)]) {
        let hidden = &mut self.active.columns[Column::Visibility as usize];
        hidden.rebuild(rows);
        let isolation = &self.active.isolation;
        if !isolation.local.is_empty() {
            // 隔离之外的对象只加入有效集合。结束隔离后仍由作者自己的开关决定。
            hidden.affected.extend(
                rows.iter()
                    .map(|r| r.0)
                    .filter(|id| !isolation.affected.contains(id)),
            );
        }
    }

    pub fn isolating(&self) -> bool {
        !self.active.isolation.local.is_empty()
    }

    pub(crate) fn isolate(&mut self, roots: Vec<EntityId>, rows: &[(EntityId, usize, bool)]) {
        self.active.isolation.local = roots.into_iter().collect();
        self.active.isolation.rebuild(rows);
        self.rebuild_visibility(rows);
    }

    pub(crate) fn lock_roots(
        &mut self,
        roots: &[EntityId],
        locked: bool,
        rows: &[(EntityId, usize, bool)],
    ) {
        let mask = &mut self.active.columns[Column::Picking as usize];
        for &root in roots {
            if locked {
                mask.local.insert(root);
            } else {
                mask.local.remove(&root);
            }
        }
        mask.rebuild(rows);
    }

    pub(crate) fn locally_locked(&self, id: EntityId) -> bool {
        self.active.columns[Column::Picking as usize]
            .local
            .contains(&id)
    }

    pub fn toggle(&mut self, id: EntityId, col: Column, rows: &[(EntityId, usize, bool)]) {
        if self.inherited(col, id) {
            return;
        }
        let mask = &mut self.active.columns[col as usize];
        if !mask.local.remove(&id) {
            mask.local.insert(id);
        }
        match col {
            Column::Visibility => self.rebuild_visibility(rows),
            Column::Picking => mask.rebuild(rows),
        }
    }

    pub fn reset(&mut self, col: Column) {
        self.active.columns[col as usize] = BranchMask::default();
        if col == Column::Visibility {
            self.active.isolation = BranchMask::default();
        }
    }

    pub fn any(&self, col: Column) -> bool {
        !self.active.columns[col as usize].local.is_empty()
            || (col == Column::Visibility && self.isolating())
    }

    pub fn needs_sync(&self) -> bool {
        self.edit.is_some() || self.any(Column::Visibility) || self.any(Column::Picking)
    }

    pub fn affected(&self, col: Column, id: EntityId) -> bool {
        self.active.columns[col as usize].affected.contains(&id)
    }

    pub fn inherited(&self, col: Column, id: EntityId) -> bool {
        self.affected(col, id)
            && (!self.active.columns[col as usize].local.contains(&id)
                || (col == Column::Visibility
                    && self.isolating()
                    && !self.active.isolation.affected.contains(&id)))
    }

    pub fn hidden(&self) -> &HashSet<EntityId> {
        &self.active.columns[Column::Visibility as usize].affected
    }

    pub fn pickable(&self, id: EntityId) -> bool {
        !self.hidden().contains(&id) && !self.affected(Column::Picking, id)
    }
}
