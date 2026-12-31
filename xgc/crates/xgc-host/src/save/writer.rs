//! 会话线程顺序写盘。最多一份执行、一份排队，错误时保留所有未写入的快照。
use super::{Checkpoint, SaveTimes};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Instant;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use xgc_store::UserData;

type Outcome = Result<SaveTimes, String>;

struct Job {
    data: UserData,
    checkpoint: Arc<Checkpoint>,
    start: Instant,
    snapshot_ns: u64,
    done: mpsc::SyncSender<Outcome>,
}

impl Job {
    fn write(&self) -> Outcome {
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
    thread: thread::JoinHandle<()>,
}

impl Worker {
    fn spawn() -> Result<Self, String> {
        let (jobs, incoming) = mpsc::sync_channel::<Job>(LIMIT);
        let thread = thread::Builder::new()
            .name("xgc-save".into())
            .spawn(move || {
                while let Ok(job) = incoming.recv() {
                    let result = job.write();
                    let failed = result.is_err();
                    // 失败后不再碰磁盘，未执行的第二份快照仍由宿主持有。
                    if job.done.send(result).is_err() || failed {
                        break;
                    }
                }
            })
            .map_err(|e| format!("无法启动存档线程：{e}"))?;
        Ok(Self { jobs, thread })
    }

    fn stop(self) {
        drop(self.jobs);
        let _ = self.thread.join();
    }
}

const LIMIT: usize = 2;

struct Ticket {
    checkpoint: Arc<Checkpoint>,
    result: mpsc::Receiver<Outcome>,
    ready: Option<Outcome>,
}

impl Ticket {
    fn check(&mut self, wait: bool) {
        if self.ready.is_some() {
            return;
        }
        let outcome = if wait {
            self.result.recv().ok()
        } else {
            match self.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            }
        };
        self.ready = Some(outcome.unwrap_or_else(|| Err("存档线程已停止".into())));
    }
}

pub(crate) type Failure = VecDeque<Arc<Checkpoint>>;

#[derive(Default)]
pub(crate) struct Writer {
    worker: Option<Worker>,
    tickets: Rc<RefCell<VecDeque<Ticket>>>,
}

impl Writer {
    pub(super) fn len(&self) -> usize {
        self.tickets.borrow().len()
    }

    pub(super) fn full(&self) -> bool {
        self.len() == LIMIT
    }

    /// Lua 只在实际查槽时等待。回执留给宿主，不能吞掉失败或提前显示成功。
    pub(super) fn before_read(&self) -> impl Fn() + 'static {
        let tickets = self.tickets.clone();
        move || {
            for ticket in tickets.borrow_mut().iter_mut() {
                ticket.check(true);
            }
        }
    }

    pub(super) fn submit(
        &mut self,
        data: Option<&UserData>,
        checkpoint: &Arc<Checkpoint>,
        start: Instant,
        snapshot_ns: u64,
    ) -> Result<(), String> {
        assert!(!self.full());
        let (done, result) = mpsc::sync_channel(1);
        let job = Job {
            data: data.ok_or("宿主未绑定用户数据目录")?.clone(),
            checkpoint: checkpoint.clone(),
            start,
            snapshot_ns,
            done,
        };
        if self.worker.is_none() {
            self.worker = Some(Worker::spawn()?);
        }
        // 前一项可能刚刚失败。即使发送端已断开，仍按顺序保留两份快照供重试。
        let _ = self.worker.as_ref().unwrap().jobs.send(job);
        self.tickets.borrow_mut().push_back(Ticket {
            checkpoint: checkpoint.clone(),
            result,
            ready: None,
        });
        Ok(())
    }

    pub(super) fn receive(&mut self, wait: bool) -> Option<Result<SaveTimes, (String, Failure)>> {
        let mut tickets = self.tickets.borrow_mut();
        let head = tickets.front_mut()?;
        head.check(wait);
        let outcome = head.ready.take()?;
        Some(match outcome {
            Ok(times) => {
                tickets.pop_front();
                Ok(times)
            }
            Err(message) => {
                self.worker.take().expect("后台写入必须有工作线程").stop();
                Err((message, tickets.drain(..).map(|t| t.checkpoint).collect()))
            }
        })
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        while let Some(result) = self.receive(true) {
            if let Err((err, requests)) = result {
                eprintln!("退出时存档失败 '{}': {err}", requests[0].slot);
            }
        }
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
    }
}
