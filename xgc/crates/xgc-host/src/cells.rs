//! 按固定步交换原生单元。请求提前发出，数据未就绪或出错时保留原有碰撞和画面。
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::Instant;
use xgc_base::{EntityId, EntityKey};
use xgc_sim::Simulation;
use xgc_world::{PreparedCell, World, WorldCell};
mod worker;
use worker::{Job, ResultRow};

/// 由受信任的宿主提供本地原生文件及其内容索引。每个分区占有一个互不相交的连续 ID 段。
#[derive(Debug)]
pub struct CellFile {
    pub cell: WorldCell,
    pub path: PathBuf,
    pub first: EntityId,
    pub count: usize,
    pub bytes: u64,
    pub digest: String,
}

impl CellFile {
    fn range(&self) -> std::ops::Range<u64> {
        self.first.raw()..self.first.raw() + self.count as u64
    }
}

/// 对仍在读取的已取消任务同样记账。字节上限针对原生文件，非堆内存或显存估算。
#[derive(Clone, Copy, Debug)]
pub struct CellLimits {
    pub workers: usize,
    pub slots: usize,
    pub source_bytes: u64,
    pub entities: usize,
}

#[derive(Default, Debug, Clone, Copy, serde::Serialize)]
pub struct CellStats {
    pub peak_slots: usize,
    pub peak_entities: usize,
    pub peak_source_bytes: u64,
    pub jobs: u64,
    pub canceled: u64,
    pub stale: u64,
    pub failures: u64,
    pub bytes_read: u64,
    pub queue_ns: u64,
    pub read_ns: u64,
    pub decode_ns: u64,
    pub max_ready_ns: u64,
    pub activated: u64,
    pub unloaded: u64,
}

type Live = Vec<(EntityId, EntityKey)>;

/// 上一次成功提交的实测分项。申请和回收目录项等宿主工作由外层总时长覆盖。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct CellCommitTimes {
    pub validate_ns: u64,
    pub rebase_ns: u64,
    pub unload_ns: u64,
    pub append_ns: u64,
    pub physics_ns: u64,
}

struct Ticket {
    cell: WorldCell,
    canceled: Arc<AtomicBool>,
}

pub struct CellStream {
    owner: xgc_world::WorldInstance,
    needed: usize,
    catalog: BTreeMap<WorldCell, Arc<CellFile>>,
    limits: CellLimits,
    live: BTreeMap<WorldCell, Live>,
    target: Option<WorldCell>,
    wanted: BTreeSet<WorldCell>,
    waiting: VecDeque<WorldCell>,
    ready: BTreeMap<WorldCell, Result<PreparedCell, String>>,
    running: BTreeMap<u64, Ticket>,
    jobs: mpsc::Sender<Job>,
    results: mpsc::Receiver<ResultRow>,
    stats: CellStats,
    last_commit: Option<CellCommitTimes>,
}

impl CellStream {
    /// 分区身份先从运行时分配器中划出，未驻留时生成的实体也不能占用。
    pub fn new(
        world: &mut World,
        files: impl IntoIterator<Item = CellFile>,
        limits: CellLimits,
    ) -> Result<Self, String> {
        if limits.workers == 0
            || limits.workers > limits.slots
            || limits.source_bytes == 0
            || limits.entities == 0
        {
            return Err("分区预算无效".into());
        }
        let mut catalog = BTreeMap::new();
        let mut ranges = Vec::new();
        for entry in files {
            let Some(end) = entry.first.raw().checked_add(entry.count as u64) else {
                return Err("分区实体编号溢出".into());
            };
            if entry.count == 0
                || entry.bytes == 0
                || entry.bytes >= isize::MAX as u64
                || entry.digest.len() != 64
                || !entry.digest.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err("分区目录项无效".into());
            }
            ranges.push((entry.first.raw(), end));
            if catalog.insert(entry.cell, Arc::new(entry)).is_some() {
                return Err("分区坐标重复".into());
            }
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err("分区实体编号重叠".into());
        }
        for (id, _) in world.entity_keys() {
            let at = ranges.partition_point(|r| r.1 <= id.raw());
            if ranges.get(at).is_some_and(|r| r.0 <= id.raw()) {
                return Err(format!("分区 ID 与常驻实体冲突 {id}"));
            }
        }
        let end = ranges.last().ok_or("分区目录为空")?.1;
        let (jobs, results) = worker::pool(world, limits.workers)?;
        world.reserve_entity_ids(end.saturating_sub(world.next_entity_id().raw()));
        Ok(Self {
            owner: world.instance(),
            needed: 0,
            catalog,
            limits,
            live: BTreeMap::new(),
            target: None,
            wanted: BTreeSet::new(),
            waiting: VecDeque::new(),
            ready: BTreeMap::new(),
            running: BTreeMap::new(),
            jobs,
            results,
            stats: CellStats::default(),
            last_commit: None,
        })
    }

    pub fn last_commit(&self) -> Option<CellCommitTimes> {
        self.last_commit
    }

    pub fn stats(&self) -> CellStats {
        self.stats
    }
    pub fn resident(&self) -> impl Iterator<Item = WorldCell> + '_ {
        self.live.keys().copied()
    }
    pub fn pending(&self) -> usize {
        self.waiting.len() + self.running.len()
    }

    /// 提交一份完整目标集合。传送或急转可覆盖尚未完成的请求，保留交叠部分。
    pub fn request(
        &mut self,
        origin: WorldCell,
        desired: impl IntoIterator<Item = WorldCell>,
    ) -> Result<(), String> {
        let wanted: BTreeSet<_> = desired.into_iter().collect();
        if !wanted.contains(&origin) {
            return Err("目标集合未包含原点单元".into());
        }
        let union = wanted
            .iter()
            .copied()
            .chain(self.live.keys().filter(|c| !wanted.contains(c)).copied());
        let mut bytes = 0u64;
        let mut entities = 0usize;
        for (i, cell) in union.enumerate() {
            let entry = self
                .catalog
                .get(&cell)
                .ok_or_else(|| format!("未登记分区 {cell:?}"))?;
            if i >= self.limits.slots
                || entry.bytes > self.limits.source_bytes - bytes
                || entry.count > self.limits.entities - entities
            {
                return Err("新旧分区同时驻留超过预算".into());
            }
            entities += entry.count;
            bytes += entry.bytes;
        }
        for ticket in self.running.values() {
            if !wanted.contains(&ticket.cell) && !ticket.canceled.swap(true, Ordering::AcqRel) {
                self.stats.canceled += 1;
            }
        }
        self.ready
            .retain(|cell, value| wanted.contains(cell) && value.is_ok());
        self.waiting = wanted
            .iter()
            .copied()
            .filter(|cell| {
                !self.live.contains_key(cell)
                    && !self.ready.contains_key(cell)
                    && !self
                        .running
                        .values()
                        .any(|t| t.cell == *cell && !t.canceled.load(Ordering::Acquire))
            })
            .collect();
        self.target = Some(origin);
        self.needed = wanted.iter().filter(|c| !self.live.contains_key(c)).count();
        self.wanted = wanted;
        self.dispatch()
    }

    fn dispatch(&mut self) -> Result<(), String> {
        if self.waiting.is_empty() {
            return Ok(());
        }
        let mut bytes = 0;
        let mut count = 0;
        let mut slots = 0;
        for key in self
            .live
            .keys()
            .chain(self.ready.keys())
            .chain(self.running.values().map(|t| &t.cell))
        {
            let f = &self.catalog[key];
            bytes += f.bytes;
            count += f.count;
            slots += 1;
        }
        while self.running.len() < self.limits.workers {
            let Some(&cell) = self.waiting.front() else {
                break;
            };
            let entry = Arc::clone(&self.catalog[&cell]);
            if slots >= self.limits.slots
                || entry.bytes > self.limits.source_bytes - bytes
                || entry.count > self.limits.entities - count
            {
                break;
            }
            let serial = self.stats.jobs.checked_add(1).ok_or("分区请求编号耗尽")?;
            let canceled = Arc::new(AtomicBool::new(false));
            slots += 1;
            bytes += entry.bytes;
            count += entry.count;
            self.jobs
                .send(Job {
                    serial,
                    entry,
                    canceled: canceled.clone(),
                    queued: Instant::now(),
                })
                .map_err(|_| "分区线程已停止")?;
            self.waiting.pop_front();
            self.running.insert(serial, Ticket { cell, canceled });
            self.stats.jobs = serial;
            self.stats.peak_source_bytes = self.stats.peak_source_bytes.max(bytes);
            self.stats.peak_entities = self.stats.peak_entities.max(count);
            self.stats.peak_slots = self.stats.peak_slots.max(slots);
        }
        Ok(())
    }

    fn accept(&mut self, r: ResultRow) {
        let Some(ticket) = self.running.remove(&r.serial) else {
            return;
        };
        self.stats.bytes_read += r.bytes;
        self.stats.queue_ns += r.queue_ns;
        self.stats.read_ns += r.read_ns;
        self.stats.decode_ns += r.decode_ns;
        if ticket.canceled.load(Ordering::Acquire) {
            self.stats.stale += 1;
            return;
        }
        self.stats.max_ready_ns = self.stats.max_ready_ns.max(r.elapsed_ns);
        self.stats.failures += u64::from(r.value.is_err());
        self.ready.insert(ticket.cell, r.value);
    }

    /// 不等待磁盘。失败留在当前请求，重新请求时可重试出错的单元。
    pub fn poll(&mut self) -> Result<bool, String> {
        loop {
            match self.results.try_recv() {
                Ok(r) => self.accept(r),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Err("分区线程已退出".into()),
            }
        }
        self.dispatch()?;
        for (cell, r) in &self.ready {
            if let Err(e) = r {
                return Err(format!("分区 {cell:?} 加载失败：{e}"));
            }
        }
        Ok(self.target.is_some() && self.ready.len() == self.needed)
    }

    /// 初次进场或显式等待时使用，正常行进可先轮询。
    pub fn wait_ready(&mut self) -> Result<(), String> {
        if self.target.is_none() {
            return Err("尚未请求分区".into());
        }
        while !self.poll()? {
            let row = self.results.recv().map_err(|_| "分区线程已退出")?;
            self.accept(row);
        }
        Ok(())
    }

    /// 只在固定步之间提交。返回 None 表示旧邻域仍有效，调用方不应驶入缺失区域。
    pub fn try_commit(&mut self, sim: &mut Simulation) -> Result<Option<[f32; 3]>, String> {
        if !self.owner.matches(sim.world()) {
            return Err("分区请求属于另一世界".into());
        }
        if !self.poll()? {
            return Ok(None);
        }
        let next = self.target.take().expect("目标已就绪");
        let mut remove = Vec::new();
        for (cell, keys) in &self.live {
            if !self.wanted.contains(cell) {
                remove.extend_from_slice(keys);
            }
        }
        let mut added = Vec::new();
        let mut rows = Vec::new();
        for (cell, value) in std::mem::take(&mut self.ready) {
            added.push(cell);
            rows.push(value?);
        }
        let (exchange, physics) = sim.exchange_cells(next, &remove, rows)?;
        self.last_commit = Some(CellCommitTimes {
            validate_ns: exchange.validate.as_nanos() as u64,
            rebase_ns: exchange.rebase.as_nanos() as u64,
            unload_ns: exchange.unload.as_nanos() as u64,
            append_ns: exchange.append.as_nanos() as u64,
            physics_ns: physics.as_nanos() as u64,
        });
        let before = self.live.len();
        self.live.retain(|c, _| self.wanted.contains(c));
        self.stats.unloaded += (before - self.live.len()) as u64;
        for cell in added {
            let keys = self.catalog[&cell]
                .range()
                .map(|raw| {
                    let id = EntityId::from_raw(raw);
                    (id, sim.world().key(id).expect("已挂载的分区实体"))
                })
                .collect();
            self.live.insert(cell, keys);
            self.stats.activated += 1;
        }
        Ok(Some(exchange.shift))
    }
}

impl Drop for CellStream {
    fn drop(&mut self) {
        for t in self.running.values() {
            t.canceled.store(true, Ordering::Release);
        }
    }
}

impl super::ScriptedRunner {
    /// 目录与当前场景绑定，切关时整批失效。
    pub fn open_cells(
        &mut self,
        files: impl IntoIterator<Item = CellFile>,
        limits: CellLimits,
    ) -> Result<(), String> {
        if self.cells.is_some() {
            return Err("当前场景已装入分区目录".into());
        }
        self.cells = Some(CellStream::new(self.simulation.world_mut(), files, limits)?);
        Ok(())
    }

    pub fn cell_stream(&mut self) -> Option<&mut CellStream> {
        self.cells.as_mut()
    }

    pub fn try_commit_cells(&mut self) -> Result<bool, String> {
        let stream = self.cells.as_mut().ok_or("当前场景没有分区目录")?;
        let Some(shift) = stream.try_commit(&mut self.simulation)? else {
            return Ok(false);
        };
        self.translate_stages(shift);
        Ok(true)
    }
}
