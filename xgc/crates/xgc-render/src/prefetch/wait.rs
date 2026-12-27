//! 可见模型真正挡住主线程的时间。后台读、解码、上传可能与前面数帧重叠，
//! 必须按同一单调时钟与本次阻塞区间求交，不能直接累加整个任务的耗时。

use std::ops::Range;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrefetchWait {
    /// 主线程等待同名模型的总时长，含交接，不含接收后的入缓存。
    pub total: Duration,
    /// 等该模型的读任务开始，可能有别的模型正在读盘或等待交接。
    pub before_read: Duration,
    /// 解析路径与读取模型源文件。
    pub read: Duration,
    /// 解析模型和图片，包括 glTF 对外部纹理的读取。
    pub decode: Duration,
    /// 构造 GPU 资源并提交上传的 CPU 时间，不是设备执行时间。
    pub upload: Duration,
}

pub(super) struct Stages {
    pub read: Range<Instant>,
    pub decode: Option<Range<Instant>>,
    pub upload: Option<Range<Instant>>,
}

impl PrefetchWait {
    /// 余量包括读线程向解码线程交接、等待设备、取结果及没有收到结果的等待。
    pub fn other(self) -> Duration {
        self.total - self.before_read - self.read - self.decode - self.upload
    }

    pub(crate) fn record(
        &mut self,
        blocked: Range<Instant>,
        outcome: Option<&super::PrefetchOutcome>,
    ) {
        self.add(blocked, outcome.map(|job| &job.stages));
    }

    fn add(&mut self, blocked: Range<Instant>, stages: Option<&Stages>) {
        self.total += blocked.end.duration_since(blocked.start);
        let Some(stages) = stages else { return };
        let overlap = |span: &Range<Instant>| {
            span.end
                .min(blocked.end)
                .saturating_duration_since(span.start.max(blocked.start))
        };
        self.before_read += stages
            .read
            .start
            .min(blocked.end)
            .saturating_duration_since(blocked.start);
        self.read += overlap(&stages.read);
        if let Some(decode) = &stages.decode {
            self.decode += overlap(decode);
        }
        if let Some(upload) = &stages.upload {
            self.upload += overlap(upload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_blocked_part_of_each_job_counts() {
        let origin = Instant::now();
        let at = |n| origin + Duration::from_millis(n);
        let task = Stages {
            read: at(20)..at(70),
            decode: Some(at(75)..at(85)),
            upload: Some(at(90)..at(100)),
        };
        let mut first = PrefetchWait::default();
        first.add(at(63)..at(102), Some(&task));
        assert_eq!(first.total, Duration::from_millis(39));
        assert!(first.before_read.is_zero());
        assert_eq!(first.read, Duration::from_millis(7));
        assert_eq!(first.decode, Duration::from_millis(10));
        assert_eq!(first.upload, Duration::from_millis(10));
        assert_eq!(first.other(), Duration::from_millis(12));
        // 同一帧先等一个排队中的模型，再取已完成项，最后一次等待遇到线程退出。
        let mut frame = PrefetchWait::default();
        frame.add(at(10)..at(102), Some(&task));
        frame.add(at(105)..at(108), Some(&task));
        frame.add(at(110)..at(115), None);
        assert_eq!(frame.before_read, Duration::from_millis(10));
        assert_eq!(frame.read, Duration::from_millis(50));
        assert_eq!(frame.other(), Duration::from_millis(20));
        assert_eq!(frame.total, Duration::from_millis(100));
    }
}
