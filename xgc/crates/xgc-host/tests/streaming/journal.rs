//! S5 每次只在断点交出已验证的完整记录。写盘按帧号串行，机械盘
//! 寻道不阻塞下一帧。最后一个检查点也须成功写完才能结算墙钟和工作集。

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const PERIOD: usize = 60;

struct Batch {
    step: usize,
    frames: Vec<u8>,
    passes: Vec<u8>,
}

pub(super) struct Journal {
    pub frames: Vec<u8>,
    pub passes: Vec<u8>,
    tx: Option<SyncSender<Batch>>,
    worker: Option<JoinHandle<io::Result<Vec<Duration>>>>,
}

impl Journal {
    pub fn open(run: &Path, steps: usize, gpu: bool) -> Self {
        let mut frames = File::create_new(run.join("frames.tsv")).unwrap();
        writeln!(frames, "step\tzone\tphase\trender_to_submit_ns\tstep_to_submit_ns\tsubmit_to_readback_ns\tstep_to_readback_ns\tallocation_calls\tallocation_bytes\tdraws\tdraw_calls\tlogical_passes\tcached_models\tcamera_x\tprobe_rgba8\tprefetch_wait_ns\tprefetch_queue_ns\tprefetch_read_ns\tprefetch_decode_ns\tprefetch_upload_ns\tprefetch_other_ns").unwrap();
        let passes = gpu.then(|| {
            let mut file = File::create_new(run.join("gpu.tsv")).unwrap();
            writeln!(file, "step\tpass\tbegin_ns\tend_ns").unwrap();
            file
        });
        Self::start(steps, frames, passes)
    }

    fn start(
        steps: usize,
        mut frames: impl Write + Send + 'static,
        mut gpu: Option<impl Write + Send + 'static>,
    ) -> Self {
        // 两个额外名额给首帧和首次绘制。即使整个遍历期间工作线程都在等磁盘，
        // 队列至多持有一次遍历的两张表，生产方不等待、不丢样、不挪动计时边界。
        let (tx, rx) = sync_channel::<Batch>(steps.div_ceil(PERIOD) + 2);
        let worker = thread::Builder::new()
            .name("s5-journal".into())
            .spawn(move || {
                let mut elapsed = vec![Duration::ZERO; steps];
                for batch in rx {
                    let begin = Instant::now();
                    frames.write_all(&batch.frames)?;
                    frames.flush()?;
                    if !batch.passes.is_empty() {
                        let out = gpu.as_mut().expect("时间戳输出未启用");
                        out.write_all(&batch.passes)?;
                        out.flush()?;
                    }
                    elapsed[batch.step] = begin.elapsed();
                }
                Ok(elapsed)
            })
            .unwrap();
        Self {
            frames: Vec::new(),
            passes: Vec::new(),
            tx: Some(tx),
            worker: Some(worker),
        }
    }

    pub fn checkpoint(&mut self, step: usize, first_draw: bool, last: bool) -> io::Result<()> {
        if step != 0 && !first_draw && !last && (step + 1) % PERIOD != 0 {
            return Ok(());
        }
        let batch = Batch {
            step,
            frames: std::mem::take(&mut self.frames),
            passes: std::mem::take(&mut self.passes),
        };
        match self.tx.as_ref().unwrap().try_send(batch) {
            Ok(()) => Ok(()),
            Err(std::sync::mpsc::TrySendError::Full(_)) => panic!("检查点数超过遍历上限"),
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                self.join()?;
                Err(io::Error::other("记录线程提前结束"))
            }
        }
    }

    fn join(&mut self) -> io::Result<Vec<Duration>> {
        self.tx = None;
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| io::Error::other("记录线程异常退出"))?
    }

    pub fn finish(mut self) -> io::Result<Vec<Duration>> {
        assert!(
            self.frames.is_empty() && self.passes.is_empty(),
            "遗漏末批记录"
        );
        self.join()
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        // 断言失败也要让已投递的检查点写完。保留最初的失败，不在展开期间二次 panic。
        if self.worker.is_some() {
            let _ = self.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex};

    struct Sink {
        data: Arc<Mutex<Vec<u8>>>,
        block: Option<(Sender<()>, Receiver<()>)>,
    }

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if let Some((started, release)) = self.block.take() {
                started.send(()).unwrap();
                release
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)?;
            }
            self.data.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn blocked_disk_does_not_hold_the_next_frame_or_drop_a_checkpoint() {
        let (started, observed) = channel();
        let (release, go) = channel();
        let frames = Arc::new(Mutex::new(Vec::new()));
        let passes = Arc::new(Mutex::new(Vec::new()));
        let mut journal = Journal::start(
            181,
            Sink {
                data: frames.clone(),
                block: Some((started, go)),
            },
            Some(Sink {
                data: passes.clone(),
                block: None,
            }),
        );
        for step in 0..181 {
            journal.frames.push(step as u8);
            if step == 119 || step == 180 {
                journal.passes.push(step as u8);
            }
            journal.checkpoint(step, step == 8, step == 180).unwrap();
            if step == 0 {
                observed.recv_timeout(Duration::from_secs(5)).unwrap();
            }
        }
        assert!(frames.lock().unwrap().is_empty());
        release.send(()).unwrap();
        let times = journal.finish().unwrap();
        assert_eq!(*frames.lock().unwrap(), (0..=180).collect::<Vec<u8>>());
        assert_eq!(*passes.lock().unwrap(), [119, 180]);
        assert_eq!(times.len(), 181);
    }

    #[test]
    fn final_write_failure_cannot_be_lost_on_shutdown() {
        let mut journal = Journal::start(1, io::sink(), Some(std::io::Cursor::new(&mut [][..])));
        journal.frames.push(1);
        journal.passes.push(2);
        journal.checkpoint(0, true, true).unwrap();
        assert_eq!(
            journal.finish().unwrap_err().kind(),
            io::ErrorKind::WriteZero
        );
    }
}
