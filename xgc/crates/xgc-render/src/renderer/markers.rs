//! 调用线程上的墙钟边界。包含调度和驱动等待，不等同于 GPU 通道耗时。
use super::Renderer;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct CpuMarkers {
    pub(crate) upload_bytes: usize,
    pub(crate) rebuilt_items: usize,
    pub(crate) main_groups: usize,
    pub(crate) shadow_groups: usize,
    pub(crate) shadow_bytes: usize,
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
    /// 上一次视图重新提取的绘制项、重新分组的刚体批次、阴影批次和投射体矩阵上传字节。
    /// 只计准备工作，同一阴影批次绘制多个级联只计一次。主通道字节另见 last_instance_upload_bytes。
    pub fn last_batch_rebuilds(&self) -> (usize, usize, usize, usize) {
        let m = &self.markers;
        (
            m.rebuilt_items,
            m.main_groups,
            m.shadow_groups,
            m.shadow_bytes,
        )
    }

    /// 最近一次视图主绘制写入的刚体实例字节数，排除索引、蒙皮、阴影和其他上传。
    pub fn last_instance_upload_bytes(&self) -> usize {
        self.markers.upload_bytes
    }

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
