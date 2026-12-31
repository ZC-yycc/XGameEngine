//! 存档只记源文件之外的进度。预取保留原文，直到提交时才叠加最新状态。
use super::*;
use crate::save::capture_entity;
use xgc_world::{
    CellSave, CellState, CharacterController, EntityData, Parent, PhysicsBody, SaveVars, Transform,
    Velocity,
};

#[derive(Clone, Copy)]
pub(super) struct Member {
    pub id: EntityId,
    pub key: EntityKey,
    pub base: Option<Transform>,
    pub parent: Option<EntityId>,
    pub motion: bool,
}

/// 在工作线程准备。暂存世界的句柄只用来取原值，提交后换成常驻句柄。
pub(super) struct Loaded {
    pub prepared: PreparedCell,
    pub members: Vec<Member>,
}

impl Loaded {
    pub(super) fn new(prepared: PreparedCell) -> Self {
        let w = prepared.world();
        let mut members: Vec<_> = w
            .entity_keys()
            .map(|(id, key)| Member {
                id,
                key,
                base: w.get::<Transform>(key).copied(),
                parent: w.get::<Parent>(key).map(|p| p.entity),
                motion: w.has::<PhysicsBody>(key)
                    || w.has::<CharacterController>(key)
                    || w.has::<Velocity>(key),
            })
            .collect();
        members.sort_unstable_by_key(|m| m.id);
        Self { prepared, members }
    }
}

#[derive(Clone, Default)]
pub(super) struct Progress {
    pub removed: BTreeSet<EntityId>,
    pub changed: BTreeMap<EntityId, Arc<Change>>,
}

pub(super) struct Change {
    pub saved: CellState,
    // 跨单元迁移时才需要组件模板。读档时只从经过摘要校验的源文件重建。
    pub template: Option<Arc<EntityData>>,
}

impl Progress {
    pub(super) fn owner(&self, id: EntityId, fallback: WorldCell) -> WorldCell {
        self.changed.get(&id).map_or(fallback, |c| c.saved.cell)
    }

    fn delete(&mut self, id: EntityId) {
        self.changed.remove(&id);
        self.removed.insert(id);
    }
}

impl CellStream {
    pub(crate) fn home(&self, id: EntityId) -> Option<WorldCell> {
        let at = self.ranges.partition_point(|r| r.1 <= id.raw());
        self.ranges.get(at).filter(|r| r.0 <= id.raw()).map(|r| r.2)
    }

    /// 只报告最近一次成功换区或读档已提交的改动，当前邻域的实时状态由世界提供。
    pub fn saved_progress(&self) -> CellSave {
        self.to_save(&self.progress)
    }

    fn to_save(&self, p: &Progress) -> CellSave {
        CellSave {
            catalog: self.fingerprint.clone(),
            resident: self.resident().collect(),
            removed: p.removed.iter().map(|id| id.raw()).collect(),
            changed: p.changed.values().map(|c| c.saved.clone()).collect(),
        }
    }

    pub(crate) fn checkpoint(&self, w: &World, vars: &SaveVars) -> Result<CellSave, String> {
        let progress = self.capture(w, Some(vars))?;
        Ok(self.to_save(&progress))
    }

    pub(super) fn capture(&self, w: &World, vars: Option<&SaveVars>) -> Result<Progress, String> {
        if !self.owner.matches(w) {
            return Err("分区请求属于另一世界".into());
        }
        let mut progress = self.progress.clone();
        for (&cell, members) in &self.live {
            let shift = cell.relative_to(w.origin()).map(|v| v as f32);
            for member in members {
                let Member {
                    id,
                    key,
                    parent,
                    base,
                    motion,
                } = *member;
                if w.entity(key) != Some(id) {
                    if w.key(id).is_some() {
                        return Err(format!("分区 {cell:?} 实体 {id} 已换代"));
                    }
                    progress.delete(id);
                    continue;
                }
                let pose = w.get::<Transform>(key).copied();
                if pose.is_some() != base.is_some()
                    || parent != w.get::<Parent>(key).map(|p| p.entity)
                {
                    return Err(format!("分区 {cell:?} 实体 {id} 的变换或父节点定义已更换"));
                }
                let mut expected = base.unwrap_or_default();
                if parent.is_none() && base.is_some() {
                    for axis in [0, 2] {
                        expected.position[axis] += shift[axis];
                    }
                }
                let local = pose.unwrap_or_default();
                let same = local == expected;
                let prior = self.progress.changed.get(&id);
                let has_vars = vars
                    .is_some_and(|v| !v.per_entity.is_empty() && v.per_entity.contains_key(&id));
                if same && !motion && !has_vars && parent.is_none() && prior.is_none() {
                    continue;
                }
                let mut state = capture_entity(w, id, key);
                let mut owner = cell;
                if let Some(parent) = parent {
                    // 子节点随根迁移，绝不将子节点的局部坐标当成水平世界坐标。
                    let mut cursor = parent;
                    let mut remaining = members.len();
                    loop {
                        if remaining == 0 {
                            return Err(format!("分区 {cell:?} 父链成环 {id}"));
                        }
                        remaining -= 1;
                        let pk = w.key(cursor).ok_or_else(|| {
                            format!("分区 {cell:?} 缺少实体 {id} 的父节点 {cursor}")
                        })?;
                        if let Some(p) = w.get::<Parent>(pk) {
                            cursor = p.entity;
                        } else {
                            if let Some(root) = w.get::<Transform>(pk) {
                                owner = w.world_point(root.position)?.cell();
                            }
                            break;
                        }
                    }
                } else if let Some(pose) = pose {
                    if !same {
                        owner = w.world_point(pose.position)?.cell();
                    }
                    let delta = owner.relative_to(w.origin());
                    for axis in [0, 2] {
                        state.position[axis] =
                            (f64::from(pose.position[axis]) - delta[axis]) as f32;
                    }
                }
                if !self.catalog.contains_key(&owner) {
                    return Err(format!(
                        "分区 {cell:?} 实体 {id} 移入了未登记单元 {owner:?}"
                    ));
                }
                let moved = !self.catalog[&owner].range().contains(&id.raw());
                if !moved
                    && same
                    && owner == cell
                    && !has_vars
                    && state.linear_velocity == [0.; 3]
                    && state.angular_velocity == [0.; 3]
                {
                    progress.changed.remove(&id);
                    continue;
                }
                if let Some(map) = vars.and_then(|v| v.per_entity.get(&id)) {
                    state.vars.clone_from(map);
                }
                let template = if moved {
                    prior
                        .and_then(|p| p.template.clone())
                        .or_else(|| w.entity_data(id).map(Arc::new))
                } else {
                    None
                };
                progress.changed.insert(
                    id,
                    Arc::new(Change {
                        saved: CellState {
                            cell: owner,
                            entity: state,
                        },
                        template,
                    }),
                );
            }
        }
        Ok(progress)
    }
}
