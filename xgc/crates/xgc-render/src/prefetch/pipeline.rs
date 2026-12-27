//! 读盘可领先一份原文件，解码和上传只能串行。通道内的任务总量由
//! ModelPrefetch 的在飞集合限制，渲染线程提交和回收都无需等待空槽。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::{Builder, JoinHandle};

pub(super) struct Pipeline<Job> {
    tx: Option<Sender<Job>>,
    stopped: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl<Job: Send + 'static> Pipeline<Job> {
    pub(super) fn spawn<Input: Send + 'static, Output: Send + 'static>(
        read: impl Fn(Job) -> Input + Send + 'static,
        mut prepare: impl FnMut(Input) -> Output + Send + 'static,
        results: Sender<Output>,
    ) -> std::io::Result<Self> {
        let (tx, jobs) = mpsc::channel();
        let (handoff, inputs) = mpsc::sync_channel(0);
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let reader = Builder::new().name("xgc-read".into()).spawn(move || {
            for job in jobs {
                if stop.load(Ordering::Relaxed) || handoff.send(read(job)).is_err() {
                    break;
                }
            }
        })?;
        let stop = stopped.clone();
        let upload = Builder::new().name("xgc-upload".into()).spawn(move || {
            for input in inputs {
                if stop.load(Ordering::Relaxed) || results.send(prepare(input)).is_err() {
                    break;
                }
            }
        });
        let upload = match upload {
            Ok(handle) => handle,
            Err(error) => {
                drop(tx);
                let _ = reader.join();
                return Err(error);
            }
        };
        Ok(Self {
            tx: Some(tx),
            stopped,
            threads: vec![reader, upload],
        })
    }

    pub(super) fn send(&self, job: Job) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.send(job).is_ok())
    }
}

impl<Job> Drop for Pipeline<Job> {
    fn drop(&mut self) {
        // 不再读取排队的资产。先断入口，读线程退出后交接通道也随之断开。
        self.stopped.store(true, Ordering::Relaxed);
        self.tx = None;
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}
