//! 解析器划定 JSON 值边界，工作线程解码，调用线程按文件顺序写入暂存列。
//! 每个线程只保留一批已解码行。任一环提前返回时断开通道，唤醒上游，不提交部分世界。

use std::array::from_mut;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread;

use serde::de::{Error, SeqAccess};
use serde::Deserialize;
use serde_json::value::RawValue;
use xgc_world::EntityData;

use super::{empty_row, read_envelope, Decoded, Rows};

const BATCH: usize = 128;
pub(super) type Jobs<'de> = SyncSender<Vec<&'de str>>;

/// 分隔符、转义、行内换行和数组元素形态都交给 JSON 解析器，不依赖保存器缩进。
pub(super) fn split<'de, A: SeqAccess<'de>>(
    mut seq: A,
    jobs: &[Jobs<'de>],
) -> Result<(), A::Error> {
    let mut index = 0;
    for worker in jobs.iter().cycle() {
        let mut texts = Vec::with_capacity(BATCH);
        while texts.len() < BATCH {
            match seq.next_element::<&'de RawValue>() {
                Ok(Some(raw)) => {
                    texts.push(raw.get());
                    index += 1;
                }
                end => {
                    // 语法错误之前的半批也要交给调用方，先报告文件里更早的组件错误。
                    if !texts.is_empty() {
                        worker
                            .send(texts)
                            .map_err(|_| A::Error::custom("实体解码已停止"))?;
                    }
                    return end.map(|_| ()).map_err(|err| Rows::error(index, err));
                }
            }
        }
        worker
            .send(texts)
            .map_err(|_| A::Error::custom("实体解码已停止"))?;
    }
    unreachable!("并行解码至少有一个工作线程")
}

#[derive(Default)]
struct Batch {
    decoded: Vec<EntityData>,
    valid: usize,
    error: Option<String>,
}

impl Batch {
    fn decode(&mut self, texts: &[&str], scratch: &mut String) {
        self.valid = 0;
        for (index, text) in texts.iter().enumerate() {
            if index == self.decoded.len() {
                self.decoded.push(empty_row());
            }
            // 取出原文会重置 serde_json 的递归计数。补回包络、payload、entities
            // 已消耗的三层，项目和编辑文档才会在同一深度拒绝。数组只借用原行。
            scratch.clear();
            scratch.push_str("[[[");
            scratch.push_str(text);
            scratch.push_str("]]]");
            let mut de = serde_json::Deserializer::from_str(scratch);
            let nested = from_mut(from_mut(from_mut(&mut self.decoded[index])));
            if let Err(error) =
                Deserialize::deserialize_in_place(&mut de, nested).and_then(|()| de.end())
            {
                self.error = Some(error.to_string());
                return;
            }
            self.valid += 1;
        }
    }
}

struct Worker {
    ready: Receiver<Batch>,
    recycle: SyncSender<Batch>,
}

impl Worker {
    fn new<'scope>(
        scope: &'scope thread::Scope<'scope, '_>,
        jobs: Receiver<Vec<&'scope str>>,
    ) -> std::io::Result<Self> {
        let (send, ready) = sync_channel(1);
        let (recycle, pool) = sync_channel(1);
        thread::Builder::new().spawn_scoped(scope, move || {
            let mut batch = Batch::default();
            let mut scratch = String::new();
            for texts in jobs {
                batch.decode(&texts, &mut scratch);
                if send.send(batch).is_err() {
                    break;
                }
                let Ok(free) = pool.recv() else { break };
                batch = free;
            }
        })?;
        Ok(Self { ready, recycle })
    }
}

pub(super) fn restore(
    text: &str,
    count: usize,
    push: &mut dyn FnMut(&EntityData) -> Result<(), String>,
) -> Decoded {
    thread::scope(|scope| {
        let mut workers = Vec::with_capacity(count);
        let mut jobs = Vec::with_capacity(count);
        for _ in 0..count {
            let (send, recv) = sync_channel(1);
            workers.push(Worker::new(scope, recv).map_err(serde_json::Error::io)?);
            jobs.push(send);
        }
        let reader = thread::Builder::new()
            .spawn_scoped(scope, move || read_envelope(text, Rows::Batches(&jobs)))
            .map_err(serde_json::Error::io)?;
        let mut index = 0;
        // 收发严格轮转。遇到第一个关闭的通道时，其他线程也没有未提交的更早批次。
        for worker in workers.iter().cycle() {
            let Ok(batch) = worker.ready.recv() else {
                break;
            };
            for entity in &batch.decoded[..batch.valid] {
                push(entity).map_err(|err| Rows::error::<serde_json::Error>(index, err))?;
                index += 1;
            }
            if let Some(error) = batch.error {
                return Err(Rows::error(index, error));
            }
            worker
                .recycle
                .send(batch)
                .map_err(|_| serde_json::Error::custom("实体解码线程退出"))?;
        }
        reader
            .join()
            .map_err(|_| serde_json::Error::custom("世界读取线程退出"))?
    })
}
