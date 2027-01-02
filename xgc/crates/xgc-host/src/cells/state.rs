//! 存档只记源文件之外的进度。预取只合并源文件内已提交的进度，实时迁移留给固定步。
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
    pub original_xz: [f32; 2],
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
                    original_xz: row
                        .local
                        .map_or([0.; 2], |t| [t.position[0], t.position[2]]),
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

// 只暂存当前邻域实际写回的记录。发布失败时同一个缓冲区保存撤销所需的旧值。
#[derive(Default)]
pub(super) struct Patch {
    changes: Vec<(EntityId, Update)>,
    // 捕获时已经逐一核对过句柄。只有删除或迁出才改变常驻列表。
    pub departures: BTreeSet<WorldCell>,
}

enum Update {
    Original,
    Deleted,
    Saved(Arc<Change>),
}

#[derive(Clone, Default)]
pub(super) struct Progress {
    pub removed: BTreeSet<EntityId>,
    pub changed: BTreeMap<EntityId, Arc<Change>>,
    // 只索引来自其他单元的实体。按目标、持久 ID 排序，顺序与存档一致。
    pub inbound: BTreeSet<(WorldCell, EntityId)>,
}

pub(super) struct Change {
    pub saved: CellState,
    // 跨单元迁移时才需要组件模板。读档时只从经过摘要校验的源文件重建。
    pub template: Option<Arc<EntityData>>,
}

impl Progress {
    // 只为缺席单元发任务。下次提交前，本地休眠行不会改变，迁出的原行始终应剔除。
    // 活物若此时返回，提交会把原句柄移回来。取消或读档会废弃对应的暂存结果。
    pub(super) fn source(&self, file: &CellFile) -> Self {
        let mut local = Self::default();
        if self.changed.is_empty() && self.removed.is_empty() {
            return local;
        }
        let ids = file.first..EntityId::from_raw(file.range().end);
        local
            .removed
            .extend(self.removed.range(ids.clone()).copied());
        for (&id, change) in self.changed.range(ids) {
            if change.saved.cell == file.cell {
                local.changed.insert(id, Arc::clone(change));
            } else {
                local.removed.insert(id);
            }
        }
        local
    }

    pub(super) fn owner(&self, id: EntityId, fallback: WorldCell) -> WorldCell {
        self.changed.get(&id).map_or(fallback, |c| c.saved.cell)
    }

    pub(super) fn arrivals(&self, cell: WorldCell) -> impl Iterator<Item = EntityId> + '_ {
        self.inbound
            .range((cell, EntityId::from_raw(0))..=(cell, EntityId::from_raw(u64::MAX)))
            .map(|&(_, id)| id)
    }

    pub(super) fn affects(&self, file: &CellFile) -> bool {
        let ids = file.first..EntityId::from_raw(file.range().end);
        self.changed.range(ids.clone()).next().is_some()
            || self.removed.range(ids).next().is_some()
            || self.arrivals(file.cell).next().is_some()
    }

    // 每个常驻 ID 只出现一次。交换两次会同时还原进度和迁入索引。
    pub(super) fn swap(&mut self, patch: &mut Patch) {
        for (id, entry) in &mut patch.changes {
            let previous = if let Some(old) = self.changed.remove(id) {
                if old.template.is_some() {
                    self.inbound.remove(&(old.saved.cell, *id));
                }
                Update::Saved(old)
            } else if self.removed.remove(id) {
                Update::Deleted
            } else {
                Update::Original
            };
            match std::mem::replace(entry, previous) {
                Update::Deleted => {
                    self.removed.insert(*id);
                }
                Update::Saved(change) => {
                    if change.template.is_some() {
                        self.inbound.insert((change.saved.cell, *id));
                    }
                    self.changed.insert(*id, change);
                }
                Update::Original => {}
            }
        }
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
        let mut patch = self.capture(w, Some(vars))?;
        let mut progress = self.progress.clone();
        progress.swap(&mut patch);
        Ok(self.to_save(&progress))
    }

    pub(super) fn capture(&self, w: &World, vars: Option<&SaveVars>) -> Result<Patch, String> {
        if !self.owner.matches(w) {
            return Err("分区请求属于另一世界".into());
        }
        let mut patch = Patch::default();
        let poses = w.cell_poses();
        let shift = self.reference.relative_to(w.origin()).map(|v| v as f32);
        let aligned = self.reference == w.origin();
        let vars = vars.filter(|v| !v.per_entity.is_empty());
        for (&cell, members) in &self.live {
            let prior_in_cell =
                !self.progress.changed.is_empty() && self.progress.affects(&self.catalog[&cell]);
            for m in members {
                let (id, key) = (m.id, m.key);
                let Some(row) = poses(key).filter(|row| row.id == id) else {
                    if w.key(id).is_some() {
                        return Err(format!("分区 {cell:?} 实体 {id} 已换代"));
                    }
                    patch.departures.insert(cell);
                    patch.changes.push((id, Update::Deleted));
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
                    && (!prior_in_cell || !self.progress.changed.contains_key(&id))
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
                if owner != cell {
                    patch.departures.insert(cell);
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
                    if prior.is_some() {
                        patch.changes.push((id, Update::Original));
                    }
                    continue;
                }
                if let Some(map) = saved_vars {
                    state.vars.clone_from(map);
                }
                let template = if moved {
                    Some(
                        prior
                            .and_then(|p| p.template.clone())
                            .or_else(|| w.entity_data(id).map(Arc::new))
                            .ok_or_else(|| format!("迁移至 {owner:?} 的实体 {id} 缺少源定义"))?,
                    )
                } else {
                    None
                };
                patch.changes.push((
                    id,
                    Update::Saved(Arc::new(Change {
                        saved: CellState {
                            cell: owner,
                            entity: state,
                        },
                        template,
                    })),
                ));
            }
        }
        Ok(patch)
    }
}
