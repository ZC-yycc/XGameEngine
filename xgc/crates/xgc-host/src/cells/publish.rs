//! 实时迁移只在固定步边界应用。所有可失败的重建先在暂存世界完成。
use super::state::{Loaded, Progress};
use super::*;
use crate::save::normalized_rotation;
use xgc_reflect::Component;
use xgc_world::{ComponentData, GlobalTransform, PhysicsBody, Transform, Velocity};

fn sync_pose(world: &mut World, progress: Option<&Progress>, member: &state::Member) -> bool {
    // 根的显示位姿直接取局部值。物理矩阵分解会把镜像符号折进 X 轴。
    let root = member.parent.is_none();
    let visual = if root {
        world.get::<Transform>(member.key).copied()
    } else {
        xgc_sim::body_world_transform(world, member.key)
    };
    let Some(visual) = visual else { return false };
    if let Some(global) = world.get_mut::<GlobalTransform>(member.key) {
        *global = GlobalTransform::from_local(&visual);
    }
    if !world.has::<PhysicsBody>(member.key) {
        return false;
    }
    let current;
    let saved = if let Some(progress) = progress {
        let Some(c) = progress.changed.get(&member.id) else {
            return false;
        };
        &c.saved.entity
    } else {
        // 精度修正只改空间位置，速度仍取本步实际值。
        current = crate::save::capture_entity(world, member.id, member.key);
        &current
    };
    let pose = if root {
        xgc_sim::body_world_transform(world, member.key).expect("已核实根变换")
    } else {
        visual
    };
    world.queue_body_restore(
        member.id,
        pose,
        saved.linear_velocity,
        saved.angular_velocity,
    );
    true
}

impl Loaded {
    pub(super) fn overlay(
        self,
        world: &World,
        file: &CellFile,
        progress: &Progress,
        held: &BTreeSet<EntityId>,
    ) -> Result<Self, String> {
        if progress.changed.is_empty() && progress.removed.is_empty() {
            return Ok(self);
        }
        let cell = file.cell;
        if !progress.affects(file) {
            return Ok(self);
        }
        let mut data = self.prepared.world().world_data();
        drop(self.prepared);
        data.entities.retain(|e| {
            !progress.removed.contains(&e.id)
                && !held.contains(&e.id)
                && progress.owner(e.id, cell) == cell
        });
        for id in progress.arrivals(cell) {
            if held.contains(&id) {
                continue;
            }
            let template = progress.changed[&id]
                .template
                .as_deref()
                .ok_or_else(|| format!("迁移至 {cell:?} 的实体 {id} 缺少源定义"))?;
            data.next_id = data.next_id.max(id.raw() + 1);
            data.entities.push(template.clone());
        }
        for row in &mut data.entities {
            let Some(change) = progress.changed.get(&row.id) else {
                continue;
            };
            let state = &change.saved.entity;
            let pose = Transform {
                position: state.position,
                rotation: normalized_rotation(state.rotation),
                scale: state.scale,
            };
            for def in &mut row.components {
                if def.component == Transform::ID {
                    *def = ComponentData::from_component(&pose);
                } else if def.component == Velocity::ID {
                    *def = ComponentData::from_component(&Velocity {
                        linear: state.linear_velocity,
                    });
                }
            }
        }
        let mut output = Self::new(
            world
                .prepare_cell(cell, data)
                .map_err(|e| format!("分区 {cell:?} 应用进度失败：{e}"))?,
        );
        for member in &mut output.members {
            if let Ok(i) = self.members.binary_search_by_key(&member.id, |m| m.id) {
                member.base = self.members[i].base;
                member.original_xz = self.members[i].original_xz;
                member.motion = self.members[i].motion;
            } else {
                member.imported = true;
            }
        }
        Ok(output)
    }
}

impl CellStream {
    /// 同一单元先作为邻区装入再成为中心时，两次 f32 平移可能不能抵消。
    /// 对未改动的根，直接从原文坐标投影，只有实际产生舍入差时才写回。
    pub(crate) fn align_reference(&mut self, next: WorldCell, world: &mut World) -> bool {
        if self.reference == next {
            return false;
        }
        let delta = self.reference.relative_to(next).map(|v| v as f32);
        self.reference = next;
        let mut sync = false;
        for (cell, rows) in &mut self.live {
            let offset = cell.relative_to(next).map(|v| v as f32);
            let mut corrected = false;
            let mut children = false;
            for row in rows.iter_mut() {
                if row.parent.is_some() {
                    children = true;
                    continue;
                }
                row.shift(delta);
                let Some(base) = &mut row.base else { continue };
                let xz = [
                    row.original_xz[0] + offset[0],
                    row.original_xz[1] + offset[2],
                ];
                if xz == [base.position[0], base.position[2]]
                    || row.imported
                    || !self.catalog[cell].range().contains(&row.id.raw())
                {
                    continue;
                }
                // 手动平移时允许实体刚被销毁，且不能把玩家改过的位姿还原到原文。
                if world.entity(row.key) != Some(row.id)
                    || world.get::<Transform>(row.key) != Some(base)
                {
                    continue;
                }
                base.position[0] = xz[0];
                base.position[2] = xz[1];
                world.get_mut::<Transform>(row.key).unwrap().position = base.position;
                if world.has::<PhysicsBody>(row.key) {
                    sync |= sync_pose(world, None, row);
                } else if let Some(global) = world.get_mut::<GlobalTransform>(row.key) {
                    // 无父节点的静物只改变平移，不必分配父链、合成矩阵再分解。
                    global.position = base.position;
                }
                corrected = true;
            }
            if corrected && children {
                for row in rows.iter().filter(|m| m.parent.is_some()) {
                    if world.entity(row.key) == Some(row.id) {
                        sync |= sync_pose(world, None, row);
                    }
                }
            }
        }
        sync
    }

    pub(super) fn publish(
        &mut self,
        sim: &mut Simulation,
        next: WorldCell,
        incoming: BTreeMap<WorldCell, Loaded>,
        progress: &Progress,
        departures: Option<&BTreeSet<WorldCell>>,
    ) -> Result<[f32; 3], String> {
        // 读档没有捕获常驻变更，必须全量核对并替换。普通切换复用刚才的捕获结果。
        let restoring = departures.is_none();
        let world = sim.world();
        let mut remove = Vec::new();
        let mut held = BTreeSet::new();
        let mut transfers = Vec::new();
        let mut resident = 0usize;
        for (&cell, members) in &self.live {
            let leaving = restoring || !self.wanted.contains(&cell);
            if departures.is_some_and(|cells| !cells.contains(&cell)) {
                if leaving {
                    remove.extend(members.iter().map(|m| (m.id, m.key)));
                } else {
                    resident += members.len();
                }
                continue;
            }
            for m in members {
                if world.entity(m.key) != Some(m.id) {
                    if world.key(m.id).is_some() {
                        return Err(format!("分区 {cell:?} 实体 {} 已换代", m.id));
                    }
                    continue;
                }
                let target = progress.owner(m.id, cell);
                if restoring || !self.wanted.contains(&target) {
                    remove.push((m.id, m.key));
                } else {
                    resident += 1;
                    if target != cell {
                        held.insert(m.id);
                        transfers.push((target, *m));
                    }
                }
            }
        }
        let overlay = Instant::now();
        let mut peak = self.live.values().map(Vec::len).sum::<usize>();
        let mut additions = Vec::with_capacity(incoming.len());
        let mut members = Vec::with_capacity(incoming.len());
        for (cell, raw) in incoming {
            let file = &self.catalog[&cell];
            // 预取已按源 ID 段应用进度。迁入的活物沿用句柄，只有休眠迁入行需要补建。
            let loaded = if restoring || progress.arrivals(cell).any(|id| !held.contains(&id)) {
                raw.overlay(world, file, progress, &held)?
            } else {
                raw
            };
            resident += loaded.members.len();
            peak += loaded.members.len().max(file.count);
            if peak > self.limits.entities {
                return Err(format!("分区 {cell:?} 迁移后超出实体预算"));
            }
            additions.push(loaded.prepared);
            members.push((cell, loaded.members));
        }
        let overlaid = overlay.elapsed();
        let (exchange, physics) = sim.exchange_cells(next, &remove, additions)?;
        self.stats.overlay_ns += overlaid.as_nanos() as u64;
        self.last_commit = Some(CellCommitTimes {
            validate_ns: exchange.validate.as_nanos() as u64,
            rebase_ns: exchange.rebase.as_nanos() as u64,
            unload_ns: exchange.unload.as_nanos() as u64,
            append_ns: exchange.append.as_nanos() as u64,
            physics_ns: physics.as_nanos() as u64,
        });
        let before = self.live.len();
        self.live.retain(|cell, rows| {
            if restoring || !self.wanted.contains(cell) {
                return false;
            }
            if departures.is_some_and(|cells| cells.contains(cell)) {
                rows.retain(|m| {
                    !progress.removed.contains(&m.id) && progress.owner(m.id, *cell) == *cell
                });
            }
            true
        });
        self.stats.unloaded += (before - self.live.len()) as u64;
        let transfer_shift = self.reference.relative_to(next).map(|v| v as f32);
        let world = sim.world_mut();
        let align = Instant::now();
        let mut sync = self.align_reference(next, world);
        self.stats.align_ns += align.elapsed().as_nanos() as u64;
        let activate = Instant::now();
        for ((cell, mut rows), mut keys) in members.into_iter().zip(exchange.added) {
            keys.sort_unstable_by_key(|&(id, _)| id);
            let shift = cell.relative_to(next).map(|v| v as f32);
            for (m, (id, key)) in rows.iter_mut().zip(keys) {
                debug_assert_eq!(id, m.id);
                m.key = key;
                m.shift(shift);
                // 新装静态根在暂存阶段已有正确的全局值，其他分区的进度不应触发逐体计算。
                if !progress.changed.is_empty() && (m.parent.is_some() || m.motion.is_some()) {
                    sync |= sync_pose(world, Some(progress), m);
                }
            }
            self.live.insert(cell, rows);
            self.stats.activated += 1;
        }
        for (cell, mut m) in transfers {
            m.shift(transfer_shift);
            // 保留句柄时 Rapier 不会重新建体。位置可能刚由玩法改写，不能只平移旧碰撞体。
            sync |= sync_pose(world, Some(progress), &m);
            let rows = self.live.get_mut(&cell).expect("迁移目标已装入");
            let index = rows.partition_point(|row| row.id < m.id);
            rows.insert(index, m);
        }
        if sync {
            sim.restore_body_queries();
        }
        self.stats.activate_ns += activate.elapsed().as_nanos() as u64;
        debug_assert!(resident <= peak);
        self.stats.peak_entities = self.stats.peak_entities.max(peak);
        Ok(exchange.shift)
    }
}
