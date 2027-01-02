//! 调用线程上的墙钟边界。包含调度和驱动等待，不等同于 GPU 通道耗时。
use super::Renderer;
use std::time::{Duration, Instant};

/// 最近一次刚体分组打包的调用线程和任务边界，纳秒相对同一次打包的起点。
#[derive(Default, serde::Serialize)]
pub struct RigidPackTimings {
    pub previous_bytes: usize,
    pub requested_bytes: usize,
    pub resized_ns: u64,
    pub dispatch_ns: u64,
    pub joined_ns: u64,
    /// 按模型槽序记录线程号、实例数、开始、写完实例及包围盒、合并完成。
    pub tasks: Vec<[u64; 5]>,
    /// 与 tasks 同序，每项为执行线程在任务前后的累计周期、内核和用户时间。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clocks: Vec<[[u64; 3]; 2]>,
    /// 从建立投射体段盒前开始计时。每级依次记录剔除数、压实段数、索引上传字节、
    /// 选择开始、选择完成、编码完成、上传完成的相对纳秒。顺序索引和槽段命中时后两段为零。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cascades: Vec<[u64; 7]>,
    #[serde(skip)]
    pub(super) clock: Option<fn() -> [u64; 3]>,
}

#[derive(Default)]
pub(crate) struct CpuMarkers {
    pub(super) probe_frame: Option<Vec<u8>>,
    pub(crate) upload_bytes: usize,
    pub(crate) rebuilt_items: usize,
    pub(crate) main_groups: usize,
    pub(crate) shadow_groups: usize,
    pub(crate) shadow_bytes: usize,
    sky_builds: u64,
    sky: Vec<(wgpu::TextureFormat, u32, Duration)>,
    enabled: bool,
    points: Vec<(&'static str, Instant)>,
    shadow: Vec<(&'static str, Instant)>,
    packing: Option<RigidPackTimings>,
    worker_clock: Option<fn() -> [u64; 3]>,
}

impl CpuMarkers {
    pub(super) fn packing(&mut self) -> Option<&mut RigidPackTimings> {
        self.packing.as_mut().filter(|_| self.enabled)
    }

    pub(super) fn build_sky(
        &mut self,
        context: &super::GpuContext,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> crate::sky_draw::SkyPipeline {
        let start = self.enabled.then(Instant::now);
        let sky = context.create_sky_pipeline(format, samples);
        self.sky_builds += 1;
        if let Some(start) = start {
            self.sky.push((format, samples, start.elapsed()));
        }
        sky
    }

    pub(crate) fn mark(&mut self, name: &'static str) {
        if self.enabled {
            self.points.push((name, Instant::now()));
            #[cfg(test)]
            if name == "list" {
                crate::gpu_mesh::trace::phase(2);
            }
        }
    }

    pub(crate) fn mark_shadow(&mut self, name: &'static str) {
        if self.enabled {
            self.shadow.push((name, Instant::now()));
            #[cfg(test)]
            match name {
                "begin" => crate::gpu_mesh::trace::phase(3),
                "bounds" => crate::gpu_mesh::trace::phase(5),
                "submit" => crate::gpu_mesh::trace::phase(6),
                _ => (),
            }
        }
    }
}

impl Renderer {
    /// 本渲染器创建天空管线的累计次数，不含实际绘制次数。
    pub fn sky_pipeline_creations(&self) -> u64 {
        self.markers.sky_builds
    }

    /// 最近一次 CPU 采样中每次创建天空管线的目标格式、采样数与线程墙钟时长。
    pub fn sky_pipeline_timings(&self) -> &[(wgpu::TextureFormat, u32, Duration)] {
        &self.markers.sky
    }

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
        self.markers.shadow.clear();
        self.markers.sky.clear();
        self.markers.packing = None;
        self.markers.enabled = true;
    }

    /// 给分组刚体任务设置线程计数来源。只在显式采集打包记录时调用。
    /// 回调须在当前工作线程读取累计周期、内核与用户时间（后两者单位 100 ns）。
    pub fn set_rigid_pack_clock(&mut self, sample: Option<fn() -> [u64; 3]>) {
        self.markers.worker_clock = sample;
    }

    /// 开启一次 CPU 采样并跟踪分组刚体任务。普通采样不读取各工作线程时钟。
    pub fn begin_rigid_pack_markers(&mut self) {
        self.begin_cpu_markers();
        self.markers.packing = Some(RigidPackTimings {
            clock: self.markers.worker_clock,
            ..Default::default()
        });
    }

    /// 取走最近一次分组记录。当前采样未执行分组打包时返回空。
    pub fn take_rigid_pack_timings(&mut self) -> Option<RigidPackTimings> {
        self.markers.packing.take().filter(|r| !r.tasks.is_empty())
    }

    /// 结束采样。一个视图中未执行的阶段没有标记，多视图可重复出现同名标记。
    pub fn end_cpu_markers(&mut self) -> &[(&'static str, Instant)] {
        self.markers.enabled = false;
        &self.markers.points
    }

    /// 每个视图从 begin 开始，随后是各阴影阶段的结束时间。没有投影时省略未执行段。
    pub fn shadow_cpu_markers(&self) -> &[(&'static str, Instant)] {
        &self.markers.shadow
    }
}
