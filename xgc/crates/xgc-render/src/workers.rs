//! 只在 CPU 上拆分独立记录。工作线程不操作 GPU、世界写视图或资源缓存。
use rayon::{ThreadPool, ThreadPoolBuilder};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::Renderer;

pub(crate) const CHUNK: usize = 1024;

#[derive(Default)]
pub(crate) struct RenderWorkers {
    pool: Option<ThreadPool>,
    used: AtomicU64,
}

impl RenderWorkers {
    pub fn pool_for(&self, count: usize) -> Option<&ThreadPool> {
        self.pool.as_ref().filter(|_| count >= 8 * CHUNK)
    }

    pub fn begin_view(&mut self) {
        *self.used.get_mut() = 0;
    }

    /// 每个分块只记一次。统计真正拿到工作的线程，缓存命中和小批次都返回零。
    pub fn mark(&self) {
        let id = rayon::current_thread_index().expect("只在渲染线程池中计数");
        self.used.fetch_or(1 << id, Ordering::Relaxed);
    }
}

impl Renderer {
    /// 线程池归渲染器所有。只在显式请求时建池，闲置的单线程模式不启动后台线程。
    pub fn set_parallel_threads(&mut self, threads: usize) -> Result<(), String> {
        if !(1..=64).contains(&threads) {
            return Err("渲染线程数须为 1 到 64".into());
        }
        if self.parallel_threads() == threads {
            return Ok(());
        }
        self.workers.pool = if threads == 1 {
            None
        } else {
            Some(
                ThreadPoolBuilder::new()
                    .num_threads(threads)
                    .thread_name(|i| format!("xgc-draw-{i}"))
                    .build()
                    .map_err(|err| format!("创建绘制线程池失败：{err}"))?,
            )
        };
        self.workers.begin_view();
        Ok(())
    }

    pub fn parallel_threads(&self) -> usize {
        self.workers
            .pool
            .as_ref()
            .map_or(1, ThreadPool::current_num_threads)
    }

    pub fn last_view_workers(&self) -> u32 {
        self.workers.used.load(Ordering::Relaxed).count_ones()
    }
}
