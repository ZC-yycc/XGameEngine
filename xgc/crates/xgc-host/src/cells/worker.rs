//! 后台只读原生文件并构造尚未挂载的行。每个工人同时最多持有一份原文。
use super::{CellFile, Loaded, Progress};
use std::collections::BTreeSet;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::Instant;
use xgc_asset::{AssetPaths, ReadAccounting};
use xgc_world::World;

pub(super) struct Job {
    pub serial: u64,
    pub entry: Arc<CellFile>,
    pub local: Progress,
    pub collect_materials: bool,
    pub canceled: Arc<AtomicBool>,
    pub queued: Instant,
}

pub(super) struct Ready {
    pub loaded: Loaded,
    pub materials: BTreeSet<String>,
}

pub(super) struct ResultRow {
    pub serial: u64,
    pub value: Result<Ready, String>,
    pub accounting: ReadAccounting,
    pub queue_ns: u64,
    pub read_ns: u64,
    pub decode_ns: u64,
    pub elapsed_ns: u64,
}

pub(super) fn pool(
    template: &World,
    count: usize,
    assets: &Arc<AssetPaths>,
) -> Result<(mpsc::Sender<Job>, mpsc::Receiver<ResultRow>), String> {
    let (tx, rx) = mpsc::channel::<Job>();
    let (done, collect) = mpsc::channel();
    let shared = Arc::new(Mutex::new(rx));
    for i in 0..count {
        let assets = assets.clone();
        let input = Arc::clone(&shared);
        let output = done.clone();
        let scratch = template.empty_with_same_components();
        std::thread::Builder::new()
            .name(format!("xgc-cell-{i}"))
            .spawn(move || loop {
                let task = input.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok(job) = task else { break };
                let started = Instant::now();
                let mut accounting = ReadAccounting::default();
                let read = job.read(&assets, &mut accounting);
                let decoded = Instant::now();
                let value = read
                    .and_then(|bytes| job.decode(&scratch, &bytes))
                    .and_then(|raw| job.prepare(&scratch, raw));
                let end = Instant::now();
                let ns = |a: Instant, b: Instant| (b - a).as_nanos() as u64;
                if output
                    .send(ResultRow {
                        serial: job.serial,
                        value,
                        accounting,
                        queue_ns: ns(job.queued, started),
                        read_ns: ns(started, decoded),
                        decode_ns: ns(decoded, end),
                        elapsed_ns: ns(job.queued, end),
                    })
                    .is_err()
                {
                    break;
                }
            })
            .map_err(|e| e.to_string())?;
    }
    Ok((tx, collect))
}

impl Job {
    fn check(&self) -> Result<(), String> {
        if self.canceled.load(Ordering::Acquire) {
            Err("已取消".into())
        } else {
            Ok(())
        }
    }

    fn read(
        &self,
        assets: &AssetPaths,
        accounting: &mut ReadAccounting,
    ) -> Result<Vec<u8>, String> {
        let bytes = assets.read_bounded(&self.entry.path, self.entry.bytes, accounting, || {
            self.check()
        })?;
        if bytes.len() as u64 != self.entry.bytes {
            return Err("分区长度不符".into());
        }
        Ok(bytes)
    }

    pub(super) fn reload(
        assets: &AssetPaths,
        entry: Arc<CellFile>,
        template: &World,
    ) -> Result<Loaded, String> {
        let job = Job {
            serial: 0,
            entry,
            local: Progress::default(),
            collect_materials: false,
            canceled: Arc::new(AtomicBool::new(false)),
            queued: Instant::now(),
        };
        let bytes = job.read(assets, &mut Default::default())?;
        job.decode(template, &bytes)
    }

    fn prepare(&self, template: &World, raw: Loaded) -> Result<Ready, String> {
        self.check()?;
        // 先完整验证原文件，材质提示也按原文件取。进度不能遮掉文件错误或删掉预热项。
        let mut materials = BTreeSet::new();
        if self.collect_materials {
            super::catalog::collect_materials(raw.prepared.world(), &mut materials);
        }
        let loaded = raw.overlay(template, &self.entry, &self.local, &BTreeSet::new())?;
        Ok(Ready { loaded, materials })
    }

    fn decode(&self, template: &World, bytes: &[u8]) -> Result<Loaded, String> {
        self.check()?;
        let entry = &self.entry;
        let data = entry.decode(bytes)?;
        self.check()?;
        template.prepare_cell(entry.cell, data).map(Loaded::new)
    }
}
