//! 存档只记源文件之外的进度。预取保留原文，直到提交时才叠加最新状态。
use super::*;
use crate::save::capture_entity;
use xgc_world::{
    CellSave, CellState, CharacterController, EntityData, PhysicsBody, SaveVars, Transform,
    Velocity,
};

#[derive(Clone, Copy)]
pub(super) struct Member {
    pub id: EntityId,
    pub key: EntityKey,
    pub base: Option<Transform>,
    pub parent: Option<EntityId>,
    pub motion: Option<[f32; 3]>,
    pub imported: bool,
}

impl Member {
    pub(super) fn shift(&mut self, delta: [f32; 3]) {
        if self.parent.is_none() {
            if let Some(base) = &mut self.base {
                base.position[0] += delta[0];
                base.position[2] += delta[2];
            }
        }
    }

    // 原文允许根跨边界摆放。只有玩法改变水平位置才重新判定归属。
    fn destination(
        &self,
        w: &World,
        cell: WorldCell,
        pose: Option<&Transform>,
    ) -> Result<WorldCell, String> {
        if let (Some(p), Some(base)) = (pose, self.base) {
            if self.imported
                || p.position[0] != base.position[0]
                || p.position[2] != base.position[2]
            {
                return Ok(w.world_point(p.position)?.cell());
            }
        }
        Ok(cell)
    }
}

/// 在工作线程准备。暂存世界的句柄只用来取原值，提交后换成常驻句柄。
pub(super) struct Loaded {
    pub prepared: PreparedCell,
    pub members: Vec<Member>,
}

impl Loaded {
    pub(super) fn new(prepared: PreparedCell) -> Self {
        let w = prepared.world();
        let poses = w.cell_poses();
        let mut members: Vec<_> = w
            .entity_keys()
            .map(|(id, key)| {
                let row = poses(key).expect("暂存世界的有效实体");
                Member {
                    id,
                    key,
                    base: row.local.copied(),
                    parent: row.parent,
                    motion: w.get::<Velocity>(key).map(|v| v.linear).or_else(|| {
                        (w.has::<PhysicsBody>(key) || w.has::<CharacterController>(key))
                            .then_some([0.; 3])
                    }),
                    imported: false,
                }
            })
            .collect();
        drop(poses);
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
    // 同步经历世界每次 f32 平移，避免把往返舍入误差记成玩法改动。
    pub(crate) fn align_reference(&mut self, next: WorldCell) {
        if self.reference != next {
            let shift = self.reference.relative_to(next).map(|v| v as f32);
            for m in self.live.values_mut().flatten() {
                m.shift(shift);
            }
            self.reference = next;
        }
    }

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
        let poses = w.cell_poses();
        let shift = self.reference.relative_to(w.origin()).map(|v| v as f32);
        let aligned = self.reference == w.origin();
        let vars = vars.filter(|v| !v.per_entity.is_empty());
        for (&cell, members) in &self.live {
            for m in members {
                let (id, key) = (m.id, m.key);
                let Some(row) = poses(key).filter(|row| row.id == id) else {
                    if w.key(id).is_some() {
                        return Err(format!("分区 {cell:?} 实体 {id} 已换代"));
                    }
                    progress.delete(id);
                    continue;
                };
                let pose = row.local;
                if pose.is_some() != m.base.is_some() || m.parent != row.parent {
                    return Err(format!("分区 {cell:?} 实体 {id} 的变换或父节点定义已更换"));
                }
                // 先按引用比对。未改动的独立静物不复制整条基准，也不读取速度与父链。
                let shifted;
                let member = if aligned {
                    m
                } else {
                    shifted = {
                        let mut row = *m;
                        row.shift(shift);
                        row
                    };
                    &shifted
                };
                let same = pose == member.base.as_ref();
                if same
                    && member.motion.is_none()
                    && member.parent.is_none()
                    && !vars.is_some_and(|v| v.per_entity.contains_key(&id))
                    && !self.progress.changed.contains_key(&id)
                {
                    continue;
                }
                let parent = member.parent;
                let imported = member.imported;
                let prior = self.progress.changed.get(&id);
                let saved_vars = vars.and_then(|v| v.per_entity.get(&id));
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
                        let i = members
                            .binary_search_by_key(&cursor, |m| m.id)
                            .map_err(|_| format!("分区 {cell:?} 没有同区父节点 {cursor}"))?;
                        let mut root = members[i];
                        let row = poses(root.key).ok_or_else(|| {
                            format!("分区 {cell:?} 缺少实体 {id} 的父节点 {cursor}")
                        })?;
                        if let Some(p) = row.parent {
                            cursor = p;
                        } else {
                            root.shift(shift);
                            let source = if root.imported {
                                cell
                            } else {
                                self.home(cursor).unwrap_or(cell)
                            };
                            owner = root.destination(w, source, row.local)?;
                            break;
                        }
                    }
                } else if let Some(pose) = pose {
                    let source = if imported {
                        cell
                    } else {
                        self.home(id).unwrap_or(cell)
                    };
                    owner = member.destination(w, source, Some(pose))?;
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
                    && !imported
                    && same
                    && owner == cell
                    && saved_vars.is_none()
                    && state.linear_velocity == member.motion.unwrap_or([0.; 3])
                    && state.angular_velocity == [0.; 3]
                {
                    progress.changed.remove(&id);
                    continue;
                }
                if let Some(map) = saved_vars {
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
