//! 后台只读原生文件并构造尚未挂载的行。每个工人同时最多持有一份原文。
use super::{CellFile, Loaded};
use std::io::Read;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::Instant;
use xgc_world::World;

pub(super) struct Job {
    pub serial: u64,
    pub entry: Arc<CellFile>,
    pub canceled: Arc<AtomicBool>,
    pub queued: Instant,
}

pub(super) struct ResultRow {
    pub serial: u64,
    pub value: Result<Loaded, String>,
    pub bytes: u64,
    pub queue_ns: u64,
    pub read_ns: u64,
    pub decode_ns: u64,
    pub elapsed_ns: u64,
}

pub(super) fn pool(
    template: &World,
    count: usize,
) -> Result<(mpsc::Sender<Job>, mpsc::Receiver<ResultRow>), String> {
    let (tx, rx) = mpsc::channel::<Job>();
    let (done, collect) = mpsc::channel();
    let shared = Arc::new(Mutex::new(rx));
    for i in 0..count {
        let input = Arc::clone(&shared);
        let output = done.clone();
        let scratch = template.empty_with_same_components();
        std::thread::Builder::new()
            .name(format!("xgc-cell-{i}"))
            .spawn(move || loop {
                let task = input.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok(job) = task else { break };
                let started = Instant::now();
                let mut bytes = Vec::new();
                let read = job.read(&mut bytes);
                let decoded = Instant::now();
                let value = read.and_then(|()| job.decode(&scratch, &bytes));
                let end = Instant::now();
                let size = bytes.len() as u64;
                drop(bytes);
                let ns = |a: Instant, b: Instant| (b - a).as_nanos() as u64;
                if output
                    .send(ResultRow {
                        serial: job.serial,
                        value,
                        bytes: size,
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

    fn read(&self, bytes: &mut Vec<u8>) -> Result<(), String> {
        self.check()?;
        let file = std::fs::File::open(&self.entry.path).map_err(|e| e.to_string())?;
        let size = self.entry.bytes;
        if file.metadata().map_err(|e| e.to_string())?.len() != size {
            return Err("分区长度不符".into());
        }
        bytes
            .try_reserve_exact(size as usize)
            .map_err(|e| e.to_string())?;
        let mut reader = file.take(size + 1);
        let mut part = [0u8; 32768];
        loop {
            self.check()?;
            let n = reader.read(&mut part).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            if (bytes.len() + n) as u64 > size {
                return Err("分区读取中增长".into());
            }
            bytes.extend_from_slice(&part[..n]);
        }
        if bytes.len() as u64 != size {
            return Err("分区读取中截断".into());
        }
        Ok(())
    }

    pub(super) fn reload(entry: Arc<CellFile>, template: &World) -> Result<Loaded, String> {
        let job = Job {
            serial: 0,
            entry,
            canceled: Arc::new(AtomicBool::new(false)),
            queued: Instant::now(),
        };
        let mut bytes = Vec::new();
        job.read(&mut bytes)?;
        job.decode(template, &bytes)
    }

    fn decode(&self, template: &World, bytes: &[u8]) -> Result<Loaded, String> {
        self.check()?;
        let entry = &self.entry;
        if xgc_asset::content_digest(bytes) != entry.digest {
            return Err("分区摘要不符".into());
        }
        let data = xgc_store::decode_world_json(bytes).map_err(|e| e.to_string())?;
        self.check()?;
        if data.entities.len() != entry.count
            || data
                .entities
                .iter()
                .any(|e| !entry.range().contains(&e.id.raw()))
        {
            return Err("分区实体身份与目录不符".into());
        }
        template.prepare_cell(entry.cell, data).map(Loaded::new)
    }
}
