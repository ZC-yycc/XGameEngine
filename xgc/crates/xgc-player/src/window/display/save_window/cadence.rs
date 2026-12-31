//! 单次重绘的定时唤醒、重绘请求返回、取图后采样、剩余等待、实际截止和注入延迟。
//! 时间相对同一轮事件循环起点。没有经过定时器或显式重绘请求时对应列填零。
use super::*;

pub(in crate::window::display) struct Cadence {
    start: Instant,
    next_delay: Option<u64>,
    timer: u64,
    request: u64,
    delay: u64,
    sample: Option<(Instant, Duration)>,
    pub(super) rows: Vec<[u64; 6]>,
}

impl Cadence {
    pub(super) fn new(start: Instant, limit: u64, delayed: bool) -> Self {
        Self {
            start,
            next_delay: delayed.then_some(12),
            timer: 0,
            request: 0,
            delay: 0,
            sample: None,
            rows: Vec::with_capacity(2 * limit as usize),
        }
    }

    pub(super) fn timer(&mut self) {
        self.timer = self.start.elapsed().as_nanos() as u64;
    }

    pub(super) fn requested(&mut self) {
        self.request = self.start.elapsed().as_nanos() as u64;
    }

    pub(in crate::window::display) fn before_acquire(&mut self, step: u64) {
        // 仅在压力入口模拟取图之前的延迟。按模拟步触发，重复重绘不得二次触发。
        if let Some(at) = self.next_delay.filter(|at| step >= *at) {
            self.next_delay = Some(at + 24);
            let begin = Instant::now();
            std::thread::sleep(Duration::from_millis(6));
            self.delay = begin.elapsed().as_nanos() as u64;
        }
    }

    pub(in crate::window::display) fn sampled(&mut self, now: Instant, wait: Duration) {
        self.sample = Some((now, wait));
    }

    pub(super) fn finish(&mut self, due: Instant) {
        let (now, wait) = self.sample.take().expect("取图后应采样一次");
        self.rows.push([
            std::mem::take(&mut self.timer),
            std::mem::take(&mut self.request),
            (now - self.start).as_nanos() as u64,
            wait.as_nanos() as u64,
            (due - self.start).as_nanos() as u64,
            std::mem::take(&mut self.delay),
        ]);
    }
}
