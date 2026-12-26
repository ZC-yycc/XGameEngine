//! 设备时间跨度以实际 pass 首尾为准。分批回读放在帧测量区间之外，保留原有逐步像素检查。

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use xgc_render::{GpuContext, GpuResource};

#[cfg(windows)]
use super::display::Display;
use super::{report_latency, Sample};

const BATCH: usize = 120;
pub(super) const COMPOSE: &str = "xgc-s5-window-pass";

pub(super) struct Capture {
    stride: usize,
    enabled: bool,
    gpu_begin: Duration,
    tails: Vec<Tail>,
    spans: Vec<Duration>,
    pass_sums: Vec<Duration>,
    #[cfg(windows)]
    display: Option<Display>,
    presentation: Vec<Frame>,
    clock: Option<Instant>,
}

struct Tail {
    readback_end: Instant,
    checkpoint_end: Instant,
    gpu_finish: Duration,
    gpu_begin: Duration,
}

struct Frame {
    start: Instant,
    acquire: Duration,
    composite: Duration,
    present: Duration,
    end: Instant,
}

fn flag(name: &str) -> bool {
    match std::env::var(name) {
        Ok(value) if value == "1" => true,
        Err(std::env::VarError::NotPresent) => false,
        _ => panic!("{name} 只接受显式的 1，关闭时请移除该变量"),
    }
}

impl Capture {
    pub(super) fn new(steps: i32) -> (Self, GpuContext) {
        let windowed = flag("XGC_S5_WINDOW");
        let enabled = flag("XGC_S5_GPU_TIMESTAMPS") || windowed;
        let mut this = Self {
            stride: if windowed { 3 } else { 2 },
            enabled,
            gpu_begin: Duration::ZERO,
            tails: Vec::new(),
            spans: Vec::new(),
            pass_sums: Vec::new(),
            #[cfg(windows)]
            display: None,
            presentation: Vec::new(),
            clock: None,
        };
        let gpu = if windowed {
            #[cfg(windows)]
            {
                let (display, gpu) = Display::open("XGC S5", COMPOSE, false);
                this.display = Some(display);
                this.presentation.reserve(steps as usize);
                this.tails.reserve(steps as usize);
                gpu
            }
            #[cfg(not(windows))]
            panic!("S5 实窗计量需要 Windows 桌面")
        } else if enabled {
            GpuContext::headless_with_timestamps().expect("S5 需要 GPU 时间戳")
        } else {
            GpuContext::headless().expect("S5 需要可用的 wgpu 适配器")
        };
        if enabled {
            this.spans.reserve(steps as usize);
            this.pass_sums.reserve(steps as usize);
            println!(
                "S5 gpu_timestamp_period_ns={} passes_per_frame={}",
                gpu.queue().get_timestamp_period(),
                this.stride
            );
        }
        (this, gpu)
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn windowed(&self) -> bool {
        self.stride == 3
    }

    pub(super) fn start(&mut self, gpu: &mut GpuContext, step: i32) -> Option<Instant> {
        self.gpu_begin = Duration::ZERO;
        if self.enabled && step as usize % BATCH == 0 {
            let start = Instant::now();
            gpu.begin_pass_timings((self.stride * BATCH) as u32)
                .unwrap();
            self.gpu_begin = start.elapsed();
        }
        #[cfg(windows)]
        if let Some(display) = &mut self.display {
            let zero = *self.clock.get_or_insert_with(Instant::now);
            return Some(display.start_frame(zero, step as usize));
        }
        None
    }

    pub(super) fn present(
        &mut self,
        gpu: &GpuContext,
        target: &GpuResource,
        start: Option<Instant>,
    ) {
        #[cfg(windows)]
        if let Some(display) = &mut self.display {
            let p = display.present(gpu, target.as_texture().unwrap(), None, None);
            self.presentation.push(Frame {
                start: start.unwrap(),
                acquire: p.acquire,
                composite: p.composite,
                present: p.present,
                end: p.end,
            });
        }
        #[cfg(not(windows))]
        let _ = (gpu, target, start);
    }

    pub(super) fn checkpoint(
        &mut self,
        gpu: &mut GpuContext,
        samples: &[Sample],
        last: bool,
        out: &mut Vec<u8>,
    ) -> Duration {
        if !self.enabled || (!last && samples.len() % BATCH != 0) {
            return Duration::ZERO;
        }
        let start = Instant::now();
        let passes = gpu.finish_pass_timings().unwrap();
        let elapsed = start.elapsed();
        let batch = &samples[self.spans.len()..];
        assert_eq!(passes.len(), batch.len() * self.stride, "实际 pass 数不符");
        for (sample, frame) in batch.iter().zip(passes.chunks_exact(self.stride)) {
            let scene = if sample.draws == 0 {
                "xgc-clear-scene-pass"
            } else {
                "xgc-instanced-pass"
            };
            for (pass, expected) in frame.iter().zip([scene, "xgc-tone-map-pass", COMPOSE]) {
                assert_eq!(pass.label, expected, "第 {} 步", sample.step);
                writeln!(
                    out,
                    "{}\t{}\t{}\t{}",
                    sample.step,
                    pass.label,
                    pass.start.as_nanos(),
                    pass.end.as_nanos()
                )
                .unwrap();
            }
            let first = frame.iter().map(|p| p.start).min().unwrap();
            let last = frame.iter().map(|p| p.end).max().unwrap();
            let pass_sum = frame
                .iter()
                .map(|pass| pass.end - pass.start)
                .fold(Duration::ZERO, |sum, duration| sum + duration);
            assert!(last > first);
            self.spans.push(last - first);
            self.pass_sums.push(pass_sum);
        }
        elapsed
    }

    pub(super) fn frame_tail(&mut self, readback_end: Instant, gpu_finish: Duration) {
        if self.windowed() {
            self.tails.push(Tail {
                readback_end,
                checkpoint_end: Instant::now(),
                gpu_finish,
                gpu_begin: self.gpu_begin,
            });
        }
    }

    pub(super) fn report(&self, run: &Path, samples: &[Sample], writer: &[Duration]) {
        if !self.enabled {
            return;
        }
        assert_eq!(self.spans.len(), samples.len());
        assert_eq!(self.pass_sums.len(), samples.len());
        report_latency("gpu_pass_sum", self.pass_sums.iter().copied());
        report_latency("gpu_span", self.spans.iter().copied());
        let mut sorted = self.pass_sums.clone();
        sorted.sort_unstable();
        let p99 = sorted[(sorted.len() * 99).div_ceil(100) - 1].as_secs_f64() * 1_000.0;
        assert!(
            p99 <= 11.0,
            "S5 GPU pass p99 超预算：{p99:.3} ms > 11 ms，跨提交跨度另见 gpu_span"
        );
        if !self.windowed() {
            return;
        }
        assert_eq!(self.presentation.len(), samples.len());
        assert_eq!(self.tails.len(), samples.len());
        assert_eq!(writer.len(), samples.len());
        let zero = self.clock.unwrap();
        let mut out = BufWriter::new(File::create_new(run.join("present.tsv")).unwrap());
        writeln!(
            out,
            "step\tstart_ns\tacquire_ns\tcompose_submit_ns\tpresent_ns\tend_ns\treadback_end_ns\tcheckpoint_end_ns\tgpu_finish_ns\tgpu_begin_ns\twriter_ns"
        )
        .unwrap();
        for (sample, row) in samples.iter().zip(&self.presentation) {
            let tail = &self.tails[sample.step as usize];
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                sample.step,
                (row.start - zero).as_nanos(),
                row.acquire.as_nanos(),
                row.composite.as_nanos(),
                row.present.as_nanos(),
                (row.end - zero).as_nanos(),
                (tail.readback_end - zero).as_nanos(),
                (tail.checkpoint_end - zero).as_nanos(),
                tail.gpu_finish.as_nanos(),
                tail.gpu_begin.as_nanos(),
                writer[sample.step as usize].as_nanos()
            )
            .unwrap();
        }
        out.flush().unwrap();
        report_latency(
            "start_to_present",
            self.presentation.iter().map(|r| r.end - r.start),
        );
        report_latency(
            "present_gap",
            self.presentation.windows(2).map(|r| r[1].end - r[0].end),
        );
    }
}
