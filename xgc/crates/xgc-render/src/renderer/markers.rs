//! 调用线程上的墙钟边界。包含调度和驱动等待，不等同于 GPU 通道耗时。
use super::Renderer;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct CpuMarkers {
    enabled: bool,
    points: Vec<(&'static str, Instant)>,
}

impl CpuMarkers {
    pub(crate) fn mark(&mut self, name: &'static str) {
        if self.enabled {
            self.points.push((name, Instant::now()));
        }
    }
}

impl Renderer {
    /// 清空上次采样并开始本次采样。默认关闭，不读时钟。
    pub fn begin_cpu_markers(&mut self) {
        self.markers.points.clear();
        self.markers.enabled = true;
    }

    /// 结束采样。一个视图中未执行的阶段没有标记，多视图可重复出现同名标记。
    pub fn end_cpu_markers(&mut self) -> &[(&'static str, Instant)] {
        self.markers.enabled = false;
        &self.markers.points
    }
}
