//! 每个会话首次保存时创建一个写线程。只放行一份快照，下一次提交前必须结算结果。
use super::{Checkpoint, SaveTimes};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Instant;
use xgc_store::UserData;

type Outcome = Result<SaveTimes, String>;

struct Job {
    data: UserData,
    checkpoint: Arc<Checkpoint>,
    start: Instant,
    snapshot_ns: u64,
}

impl Job {
    fn write(self) -> Outcome {
        let before = Instant::now();
        let root = self.data.root()?;
        let root_ns = before.elapsed().as_nanos() as u64;
        let save = self
            .checkpoint
            .snapshot
            .as_ref()
            .ok_or("未能捕获存档快照")?;
        let receipt = xgc_store::write_save(&root, &self.checkpoint.slot, save)
            .map_err(|err| format!("{}：{err}", root.display()))?;
        eprintln!("已存档: {}", receipt.relative);
        Ok(SaveTimes {
            snapshot_ns: self.snapshot_ns,
            queue_ns: (before - self.start).as_nanos() as u64 - self.snapshot_ns,
            root_ns,
            write: receipt.times,
            total_ns: self.start.elapsed().as_nanos() as u64,
        })
    }
}

struct Worker {
    jobs: mpsc::SyncSender<Job>,
    results: mpsc::Receiver<Outcome>,
    thread: thread::JoinHandle<()>,
}

impl Worker {
    fn spawn() -> Result<Self, String> {
        let (jobs, incoming) = mpsc::sync_channel::<Job>(1);
        let (done, results) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("xgc-save".into())
            .spawn(move || {
                while let Ok(job) = incoming.recv() {
                    if done.send(job.write()).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("无法启动存档线程：{e}"))?;
        Ok(Self {
            jobs,
            results,
            thread,
        })
    }

    fn stop(self) {
        drop(self.jobs);
        let _ = self.thread.join();
    }
}

#[derive(Default)]
pub(crate) struct Writer {
    worker: Option<Worker>,
    pending: Option<Arc<Checkpoint>>,
}

impl Writer {
    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn submit(
        &mut self,
        data: Option<&UserData>,
        checkpoint: &Arc<Checkpoint>,
        start: Instant,
        snapshot_ns: u64,
    ) -> Result<(), String> {
        assert!(!self.pending());
        let job = Job {
            data: data.ok_or("宿主未绑定用户数据目录")?.clone(),
            checkpoint: checkpoint.clone(),
            start,
            snapshot_ns,
        };
        if self.worker.is_none() {
            self.worker = Some(Worker::spawn()?);
        }
        if self.worker.as_ref().unwrap().jobs.send(job).is_err() {
            return Err(self.disconnected());
        }
        self.pending = Some(checkpoint.clone());
        Ok(())
    }

    fn disconnected(&mut self) -> String {
        self.worker.take().expect("已创建写线程").stop();
        "存档线程已停止".into()
    }

    pub(super) fn receive(&mut self, wait: bool) -> Option<(Arc<Checkpoint>, Outcome)> {
        self.pending.as_ref()?;
        let worker = self.worker.as_ref().expect("后台写入必须有工作线程");
        let outcome = if wait {
            worker.results.recv().ok()
        } else {
            match worker.results.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => None,
            }
        };
        let checkpoint = self.pending.take().unwrap();
        Some((
            checkpoint,
            outcome.unwrap_or_else(|| Err(self.disconnected())),
        ))
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Some((request, Err(err))) = self.receive(true) {
            eprintln!("退出时存档失败 '{}': {err}", request.slot);
        }
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
    }
}
