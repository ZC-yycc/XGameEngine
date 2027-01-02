//! 帧末读档先取消并回收旧预取，再检查受影响的原文与父链，最后一次替换驻留集合。
use super::state::{Change, Progress};
use super::*;
use xgc_world::{SaveGame, WorldPoint};

impl CellStream {
    pub(crate) fn restore(
        &mut self,
        sim: &mut Simulation,
        save: &SaveGame,
    ) -> Result<[f32; 3], String> {
        let w = sim.world();
        if !self.owner.matches(w) || save.cells.catalog != self.fingerprint {
            return Err("分区目录指纹或世界身份不符".into());
        }
        for state in &save.entities {
            if self.home(EntityId::from_raw(state.id)).is_some() {
                return Err(format!("常驻实体 {} 与分区范围冲突", state.id));
            }
        }
        let wanted: BTreeSet<_> = save.cells.resident.iter().copied().collect();
        let mut dirty = BTreeSet::new();
        let mut progress = Progress::default();
        for &raw in &save.cells.removed {
            let id = EntityId::from_raw(raw);
            dirty.insert(
                self.home(id)
                    .ok_or_else(|| format!("删除身份不属于已登记分区 {id}"))?,
            );
            progress.removed.insert(id);
        }
        for change in &save.cells.changed {
            let id = EntityId::from_raw(change.entity.id);
            let source = self
                .home(id)
                .ok_or_else(|| format!("存档身份不属于已登记分区 {id}"))?;
            if !self.catalog.contains_key(&change.cell) {
                return Err(format!("实体 {id} 目标分区未登记 {:?}", change.cell));
            }
            dirty.insert(source);
            progress.changed.insert(
                id,
                Arc::new(Change {
                    saved: change.clone(),
                    template: None,
                }),
            );
        }
        // 旧与新邻域即使重叠，也要分别为两个版本预留空间。休眠区的检查逐区释放。
        let mut bytes = 0;
        let mut count = self.live.values().map(Vec::len).sum::<usize>();
        let mut slots = 0;
        for (cell, loading) in self
            .live
            .keys()
            .map(|c| (c, false))
            .chain(wanted.iter().map(|c| (c, true)))
        {
            let f = self
                .catalog
                .get(cell)
                .ok_or_else(|| format!("未登记分区 {cell:?}"))?;
            if slots >= self.limits.slots
                || f.bytes > self.limits.source_bytes - bytes
                || (loading && f.count > self.limits.entities - count)
            {
                return Err(format!("分区 {cell:?} 读档新旧邻域同时驻留超过预算"));
            }
            bytes += f.bytes;
            if loading {
                count += f.count;
            }
            slots += 1;
        }
        self.target = None;
        self.upcoming.take();
        self.waiting.clear();
        self.ready.clear();
        for t in self.running.values() {
            if !t.canceled.swap(true, Ordering::AcqRel) {
                self.stats.canceled += 1;
            }
        }
        while !self.running.is_empty() {
            let result = self.results.recv().map_err(|_| "分区线程已退出")?;
            self.accept(result);
        }
        let mut incoming = BTreeMap::new();
        for &cell in dirty.difference(&wanted).chain(wanted.iter()) {
            let file = &self.catalog[&cell];
            if !wanted.contains(&cell) {
                let old: usize = self.live.values().map(Vec::len).sum();
                let used: u64 = self.live.keys().map(|c| self.catalog[c].bytes).sum();
                if self.live.len() >= self.limits.slots
                    || file.bytes > self.limits.source_bytes - used
                    || file.count > self.limits.entities - old
                {
                    return Err(format!("分区 {cell:?} 读档检查超过预算"));
                }
            }
            let raw = Job::reload(&self.assets, file.clone(), w)
                .map_err(|e| format!("分区 {cell:?} 读档校验失败：{e}"))?;
            for member in &raw.members {
                let id = member.id;
                if progress.removed.contains(&id) {
                    continue;
                }
                let owner = progress.owner(id, cell);
                if let Some(parent) = member.parent {
                    if progress.removed.contains(&parent) || progress.owner(parent, cell) != owner {
                        return Err(format!("分区 {cell:?} 实体 {id} 缺少同区父节点 {parent}"));
                    }
                }
                if let Some(change) = progress.changed.get_mut(&id) {
                    if member.parent.is_none() && owner != cell {
                        let point =
                            WorldPoint::new(owner, change.saved.entity.position.map(f64::from))?;
                        if member.base.is_none() || point.cell() != owner {
                            return Err(format!("分区 {owner:?} 实体 {id} 局部位置错误"));
                        }
                    }
                    if owner != cell {
                        let source =
                            raw.prepared.world().entity_data(id).ok_or_else(|| {
                                format!("迁移至 {owner:?} 的实体 {id} 缺少源定义")
                            })?;
                        Arc::get_mut(change).expect("尚未发布的分区进度").template =
                            Some(Arc::new(source));
                        progress.inbound.insert((owner, id));
                    }
                }
            }
            if wanted.contains(&cell) {
                incoming.insert(cell, raw);
            }
        }
        self.wanted = wanted;
        let shift = self.publish(sim, save.origin, incoming, &progress, None)?;
        self.progress = progress;
        self.stats.peak_slots = self.stats.peak_slots.max(slots);
        self.stats.peak_source_bytes = self.stats.peak_source_bytes.max(bytes);
        self.stats.peak_entities = self.stats.peak_entities.max(count);
        Ok(shift)
    }
}
