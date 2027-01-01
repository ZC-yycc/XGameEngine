//! 同一重绘的窗口线程、队列提交和设备时钟。全程不等待查询结果。
use super::*;
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        Threading::{GetCurrentThread, GetThreadTimes},
        WindowsProgramming::QueryThreadCycleTime,
    },
};

// 线程时间是系统累计的 100 ns 单位，观测粒度可能比一帧更粗。周期数单独报告。
pub(super) fn thread() -> [u64; 3] {
    let mut cycles = 0;
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: 伪句柄仅在当前线程使用。所有输出都指向独立且可写的本地变量。
    unsafe {
        let handle = GetCurrentThread();
        assert_ne!(QueryThreadCycleTime(handle, &mut cycles), 0);
        assert_ne!(
            GetThreadTimes(handle, &mut start, &mut end, &mut kernel, &mut user),
            0
        );
    }
    let ticks = |v: FILETIME| u64::from(v.dwLowDateTime) | (u64::from(v.dwHighDateTime) << 32);
    [cycles, ticks(kernel), ticks(user)]
}

pub(super) struct Trace {
    cpu: Vec<[u64; 3]>,
    shadow: Vec<[u64; 8]>,
    sky: Vec<(usize, wgpu::TextureFormat, u32, u64)>,
    batches: Vec<(usize, usize, usize, usize)>,
    submits: Vec<(&'static str, Duration)>,
    textures: Vec<(usize, u64, xgc_render::MaterialUpdateStats)>,
}

impl Trace {
    pub(super) fn new(frames: usize) -> Self {
        Self {
            cpu: Vec::with_capacity(frames),
            shadow: Vec::with_capacity(frames),
            sky: Vec::with_capacity(2 * frames),
            batches: Vec::with_capacity(frames),
            submits: Vec::with_capacity(5 * frames),
            textures: Vec::with_capacity(2),
        }
    }

    pub(super) fn record(&mut self, start: [u64; 3], gpu: &GpuContext, renderer: &Renderer) {
        let end = thread();
        self.cpu.push(std::array::from_fn(|i| end[i] - start[i]));
        let n = self.cpu.len();
        self.batches.push(renderer.last_batch_rebuilds());
        let points = renderer.shadow_cpu_markers();
        assert!(points.iter().map(|m| m.0).eq(SHADOW_STAGES));
        self.shadow.push(std::array::from_fn(|i| {
            (points[i + 1].1 - points[i].1).as_nanos() as u64
        }));
        for &(format, samples, duration) in renderer.sky_pipeline_timings() {
            self.sky
                .push((n - 1, format, samples, duration.as_nanos() as u64));
        }
        assert_eq!(gpu.drain_submission_timings(&mut self.submits), Some(n * 8));
        assert_eq!(self.submits.len(), n * 5);
        let bytes = renderer.project_texture_bytes();
        if self.textures.last().is_none_or(|old| old.1 != bytes) {
            self.textures
                .push((n - 1, bytes, renderer.material_update_stats()));
        }
    }

    pub(super) fn finish(self, gpu: &mut GpuContext) -> serde_json::Value {
        let times = gpu.finish_pass_timings().unwrap();
        let labels = times[..8].iter().map(|t| t.label).collect::<Vec<_>>();
        let submit = self.submits[..5].iter().map(|t| t.0).collect::<Vec<_>>();
        let passes = times
            .chunks_exact(8)
            .map(|row| {
                assert!(row.iter().map(|t| t.label).eq(labels.iter().copied()));
                row.iter()
                    .map(|t| [t.start.as_nanos() as u64, t.end.as_nanos() as u64])
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let calls = self
            .submits
            .chunks_exact(5)
            .map(|row| {
                assert!(row.iter().map(|t| t.0).eq(submit.iter().copied()));
                row.iter()
                    .map(|t| t.1.as_nanos() as u64)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let sky = self
            .sky
            .into_iter()
            .map(|(frame, format, samples, ns)| (frame, format!("{format:?}"), samples, ns))
            .collect::<Vec<_>>();
        serde_json::json!({
            "shadow_labels": &SHADOW_STAGES[1..], "shadow_ns": self.shadow,
            "sky_builds":sky,"batches":self.batches,
            "thread":self.cpu,"submit_labels":submit,"submit_ns":calls,"pass_labels":labels,
            "pass_ns":passes,"textures":self.textures, "period_ns":gpu.queue().get_timestamp_period()
        })
    }
}

const SHADOW_STAGES: [&str; 9] = [
    "begin", "bounds", "fit", "targets", "casters", "pack", "upload", "encode", "submit",
];
