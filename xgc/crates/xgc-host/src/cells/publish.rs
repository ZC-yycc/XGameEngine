//! 就绪数据只在固定步边界应用进度。所有可失败的重建先在暂存世界完成。
use super::state::{Loaded, Progress};
use super::*;
use crate::save::normalized_rotation;
use xgc_reflect::Component;
use xgc_world::{ComponentData, GlobalTransform, PhysicsBody, Transform, Velocity};

fn sync_pose(world: &mut World, progress: &Progress, member: &state::Member) -> bool {
    let Some(pose) = xgc_sim::body_world_transform(world, member.key) else {
        return false;
    };
    if let Some(global) = world.get_mut::<GlobalTransform>(member.key) {
        *global = GlobalTransform::from_local(&pose);
    }
    let Some(c) = progress.changed.get(&member.id) else {
        return false;
    };
    if !world.has::<PhysicsBody>(member.key) {
        return false;
    }
    let saved = &c.saved.entity;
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
        let owns = |id: EntityId| file.range().contains(&id.raw());
        let needs = progress
            .changed
            .iter()
            .any(|(&id, c)| owns(id) || c.saved.cell == cell)
            || progress.removed.iter().any(|&id| owns(id));
        if !needs {
            return Ok(self);
        }
        let mut data = self.prepared.world().world_data();
        data.entities.retain(|e| {
            !progress.removed.contains(&e.id)
                && !held.contains(&e.id)
                && progress.owner(e.id, cell) == cell
        });
        for (&id, c) in &progress.changed {
            if c.saved.cell != cell || owns(id) || held.contains(&id) {
                continue;
            }
            let template = c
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
                member.motion = self.members[i].motion;
            } else {
                member.imported = true;
            }
        }
        Ok(output)
    }
}

impl CellStream {
    pub(super) fn publish(
        &mut self,
        sim: &mut Simulation,
        next: WorldCell,
        incoming: BTreeMap<WorldCell, Loaded>,
        progress: Progress,
        restoring: bool,
    ) -> Result<[f32; 3], String> {
        let world = sim.world();
        let mut remove = Vec::new();
        let mut held = BTreeSet::new();
        let mut transfers = Vec::new();
        let mut resident = 0usize;
        for (&cell, members) in &self.live {
            let leaving = restoring || !self.wanted.contains(&cell);
            if !restoring && progress.changed.is_empty() && progress.removed.is_empty() {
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
        let mut peak = self.live.values().map(Vec::len).sum::<usize>();
        let mut additions = Vec::with_capacity(incoming.len());
        let mut members = Vec::with_capacity(incoming.len());
        for (cell, raw) in incoming {
            let original = raw.members.len();
            let loaded = raw.overlay(world, &self.catalog[&cell], &progress, &held)?;
            resident += loaded.members.len();
            peak += loaded.members.len().max(original);
            if peak > self.limits.entities {
                return Err(format!("分区 {cell:?} 迁移后超出实体预算"));
            }
            additions.push(loaded.prepared);
            members.push((cell, loaded.members));
        }
        let (exchange, physics) = sim.exchange_cells(next, &remove, additions)?;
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
            if !progress.removed.is_empty() || !progress.changed.is_empty() {
                rows.retain(|m| {
                    !progress.removed.contains(&m.id) && progress.owner(m.id, *cell) == *cell
                });
            }
            true
        });
        self.stats.unloaded += (before - self.live.len()) as u64;
        let transfer_shift = self.reference.relative_to(next).map(|v| v as f32);
        self.align_reference(next);
        let mut sync = false;
        let world = sim.world_mut();
        for ((cell, mut rows), mut keys) in members.into_iter().zip(exchange.added) {
            keys.sort_unstable_by_key(|&(id, _)| id);
            let shift = cell.relative_to(next).map(|v| v as f32);
            for (m, (id, key)) in rows.iter_mut().zip(keys) {
                debug_assert_eq!(id, m.id);
                m.key = key;
                m.shift(shift);
                if !progress.changed.is_empty() {
                    sync |= sync_pose(world, &progress, m);
                }
            }
            self.live.insert(cell, rows);
            self.stats.activated += 1;
        }
        for (cell, mut m) in transfers {
            m.shift(transfer_shift);
            // 保留句柄时 Rapier 不会重新建体。位置可能刚由玩法改写，不能只平移旧碰撞体。
            sync |= sync_pose(world, &progress, &m);
            let rows = self.live.get_mut(&cell).expect("迁移目标已装入");
            let index = rows.partition_point(|row| row.id < m.id);
            rows.insert(index, m);
        }
        if sync {
            sim.restore_body_queries();
        }
        debug_assert!(resident <= peak);
        self.stats.peak_entities = self.stats.peak_entities.max(peak);
        self.progress = progress;
        Ok(exchange.shift)
    }
}
