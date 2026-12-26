//! 大型原生世界的分批读取。空白和相邻行只用来猜测切点，不能替代 JSON 校验。
//! 每批须独立还原为非空实体数组，包络也须确认切出的正是 payload.entities。
//! 猜错时丢掉暂存列，用同一份原文逐项读，保留合法的任意排版和文件首错。

use std::array::from_mut;
use std::io::{self, Read};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread;

use serde::Deserialize;
use xgc_world::{EntityData, WorldData};

use super::{read_envelope, Envelope, Rows};

const BLOCK: usize = 128 * 1024;
type Header = Envelope<WorldData<()>>;

pub(super) enum Input<'a> {
    Memory(&'a [u8]),
    Stream(&'a mut (dyn Read + Send), Vec<u8>),
}

impl Input<'_> {
    /// 每个字节只从源文件取一次。读到一半发现切点不合适时继续读同一个句柄，
    /// 避免文件此时被编辑器替换，把两份世界拼在一起。
    pub(super) fn prefix(&mut self, end: usize) -> io::Result<&[u8]> {
        match self {
            Self::Memory(bytes) => Ok(&bytes[..end.min(bytes.len())]),
            Self::Stream(reader, bytes) => {
                if bytes.len() < end {
                    reader.take((end - bytes.len()) as u64).read_to_end(bytes)?;
                }
                Ok(bytes)
            }
        }
    }
}

fn header(prefix: &[u8], suffix: &[u8]) -> Option<Header> {
    let mut bytes = Vec::with_capacity(prefix.len() + suffix.len() + 3);
    bytes.extend_from_slice(prefix);
    bytes.extend_from_slice(b"\"x\"");
    bytes.extend_from_slice(suffix);
    let shell = std::str::from_utf8(&bytes).ok()?;
    let marker = &shell[prefix.len() + 1..prefix.len() + 2];
    read_envelope(shell, Rows::Marker(marker)).ok()
}

fn feed(
    input: &mut Input<'_>,
    jobs: Vec<SyncSender<Vec<u8>>>,
) -> io::Result<Option<(Header, usize)>> {
    const KEY: &[u8] = b"\n    \"entities\": [";
    const END: &[u8] = b"\n    ]";
    let bytes = input.prefix(BLOCK)?;
    let Some(key) = bytes.windows(KEY.len()).position(|w| w == KEY) else {
        return Ok(None);
    };
    let open = key + KEY.len() - 1;
    let mut start = open + 1;
    let mut end = BLOCK;
    for (i, worker) in jobs.iter().cycle().enumerate() {
        let bytes = input.prefix(end)?;
        let last = bytes.len() < end;
        let body = &bytes[start..];
        let cut = if last {
            body.windows(END.len()).rposition(|w| w == END)
        } else {
            body.windows(3).rposition(|w| w == b"},\n").map(|i| i + 1)
        };
        let Some(cut) = cut else {
            return Ok(None);
        };
        // 补回包络、payload 和 entities 已占的三层，递归上限与完整文档一致。
        let mut batch = Vec::with_capacity(cut + 6);
        batch.extend_from_slice(b"[[[");
        batch.extend_from_slice(&body[..cut]);
        batch.extend_from_slice(b"]]]");
        if worker.send(batch).is_err() {
            return Ok(None);
        }
        if last {
            return Ok(header(&bytes[..open], &body[cut + END.len()..]).map(|h| (h, i + 1)));
        }
        start += cut + 1;
        end = start + BLOCK;
    }
    unreachable!("并行解码至少有一个工作线程")
}

struct Worker {
    ready: Receiver<Vec<EntityData>>,
    recycle: SyncSender<Vec<EntityData>>,
}

impl Worker {
    fn new<'scope>(
        scope: &'scope thread::Scope<'scope, '_>,
        jobs: Receiver<Vec<u8>>,
    ) -> io::Result<Self> {
        let (send, ready) = sync_channel(1);
        let (recycle, pool) = sync_channel(1);
        thread::Builder::new().spawn_scoped(scope, move || {
            let mut rows = Vec::new();
            for bytes in jobs {
                let Ok(text) = std::str::from_utf8(&bytes) else {
                    break;
                };
                let mut de = serde_json::Deserializer::from_str(text);
                let nested = from_mut(from_mut(&mut rows));
                if Deserialize::deserialize_in_place(&mut de, nested).is_err()
                    || de.end().is_err()
                    || rows.is_empty()
                    || send.send(rows).is_err()
                {
                    break;
                }
                let Ok(free) = pool.recv() else { break };
                rows = free;
            }
        })?;
        Ok(Self { ready, recycle })
    }
}

pub(super) fn restore(
    input: &mut Input<'_>,
    count: usize,
    push: &mut dyn FnMut(&EntityData) -> Result<(), String>,
) -> io::Result<Option<Header>> {
    thread::scope(|scope| {
        let mut workers = Vec::with_capacity(count);
        let mut jobs = Vec::with_capacity(count);
        for _ in 0..count {
            let (send, recv) = sync_channel(1);
            workers.push(Worker::new(scope, recv)?);
            jobs.push(send);
        }
        let reader = thread::Builder::new().spawn_scoped(scope, move || feed(input, jobs))?;
        let mut accepted = 0;
        'receive: for worker in workers.iter().cycle() {
            let Ok(batch) = worker.ready.recv() else {
                break;
            };
            for entity in &batch {
                if push(entity).is_err() {
                    break 'receive;
                }
            }
            accepted += 1;
            if worker.recycle.send(batch).is_err() {
                break;
            }
        }
        // 中途拒绝必须先唤醒等待回收缓冲的工作线程，再等读取线程退出。
        drop(workers);
        let result = reader
            .join()
            .map_err(|_| io::Error::other("世界读取线程退出"))??;
        Ok(result
            .filter(|(_, submitted)| *submitted == accepted)
            .map(|(header, _)| header))
    })
}
