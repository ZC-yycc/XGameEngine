//! 可选的 GPU 时间戳采集。每个已接线的 pass 占两个独立槽，整批提交结束后才回读。

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{GpuContext, GpuError};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug)]
pub struct GpuPassTiming {
    pub label: &'static str,
    /// 相对于本批最早时间戳的设备时钟。不同 pass 的区间可以重叠。
    pub start: Duration,
    pub end: Duration,
}

pub(super) struct TimestampCapture {
    queries: Vec<wgpu::QuerySet>,
    max_passes: u32,
    records: Mutex<Records>,
}

struct Records {
    labels: Vec<&'static str>,
    submissions: Vec<(&'static str, Duration)>,
    overflow: bool,
}

// 每个通道占首尾两个槽。长路线只在结束后回读，避免每个查询集用完时停顿。
const PASSES_PER_SET: u32 = wgpu::QUERY_SET_MAX_QUERIES / 2;
const PASS_LIMIT: u32 = PASSES_PER_SET * 16;

impl GpuContext {
    /// 采集已接线的生产 pass，含阴影、实例化、天空、空场景清屏、MSAA resolve、TAA、色调映射和 FXAA。
    pub fn begin_pass_timings(&mut self, max_passes: u32) -> Result<(), GpuError> {
        if !self
            .device()
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return Err(GpuError::Readback("当前设备未启用 TIMESTAMP_QUERY".into()));
        }
        if self.timestamps.is_some() {
            return Err(GpuError::Readback("已在采集 GPU 时间戳".into()));
        }
        if !(1..=PASS_LIMIT).contains(&max_passes) {
            return Err(GpuError::Readback(format!(
                "GPU pass 采集数量越界：{max_passes}"
            )));
        }
        let queries = (0..max_passes.div_ceil(PASSES_PER_SET))
            .map(|i| {
                let passes = (max_passes - i * PASSES_PER_SET).min(PASSES_PER_SET);
                self.device().create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("xgc-pass-timestamps"),
                    ty: wgpu::QueryType::Timestamp,
                    count: passes * 2,
                })
            })
            .collect();
        self.timestamps = Some(TimestampCapture {
            queries,
            max_passes,
            records: Mutex::new(Records {
                labels: Vec::with_capacity(max_passes as usize),
                submissions: Vec::with_capacity(max_passes as usize),
                overflow: false,
            }),
        });
        Ok(())
    }

    /// 将宿主合成 pass 纳入同一设备时钟。仅在实际开始录制 pass 时领取槽位。
    pub fn pass_timestamps(
        &self,
        label: &'static str,
    ) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let capture = self.timestamps.as_ref()?;
        let mut records = capture.records.lock().unwrap();
        let pass = records.labels.len() as u32;
        if pass == capture.max_passes {
            records.overflow = true;
            return None;
        }
        records.labels.push(label);
        let slot = (pass % PASSES_PER_SET) * 2;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &capture.queries[(pass / PASSES_PER_SET) as usize],
            beginning_of_pass_write_index: Some(slot),
            end_of_pass_write_index: Some(slot + 1),
        })
    }

    /// 只量已接入的队列提交调用，不含命令编码和等待完成。普通绘制不读时钟。
    #[inline]
    pub(crate) fn submit_pass(&self, label: &'static str, commands: wgpu::CommandBuffer) {
        let Some(capture) = &self.timestamps else {
            self.queue().submit(Some(commands));
            return;
        };
        let begin = Instant::now();
        self.queue().submit(Some(commands));
        let elapsed = begin.elapsed();
        let mut records = capture.records.lock().unwrap();
        if records.submissions.len() < capture.max_passes as usize {
            records.submissions.push((label, elapsed));
        } else {
            records.overflow = true;
        }
    }

    /// 在帧边界取出新增的提交记录，返回本批已录制的累计通道数。不会提交或等待 GPU。
    pub fn drain_submission_timings(
        &self,
        output: &mut Vec<(&'static str, Duration)>,
    ) -> Option<usize> {
        let mut records = self.timestamps.as_ref()?.records.lock().unwrap();
        output.append(&mut records.submissions);
        Some(records.labels.len())
    }

    /// 返回录制顺序的样本。resolve、拷贝和等待都发生在调用方的计时区间之后。
    pub fn finish_pass_timings(&mut self) -> Result<Vec<GpuPassTiming>, GpuError> {
        let capture = self
            .timestamps
            .take()
            .ok_or_else(|| GpuError::Readback("未开始采集 GPU 时间戳".into()))?;
        let records = capture.records.into_inner().unwrap();
        if records.overflow {
            return Err(GpuError::Readback("GPU 时间戳样本超出预留槽位".into()));
        }
        if records.labels.is_empty() {
            return Ok(Vec::new());
        }
        let mut ticks = Vec::with_capacity(records.labels.len() * 2);
        for (queries, labels) in capture
            .queries
            .iter()
            .zip(records.labels.chunks(PASSES_PER_SET as usize))
        {
            ticks.extend(self.read_timestamps(queries, labels.len() as u32 * 2)?);
        }
        let origin = *ticks.iter().min().unwrap();
        let period = f64::from(self.queue().get_timestamp_period());
        if !period.is_finite() || period <= 0.0 {
            return Err(GpuError::Readback("设备未提供有效的时间戳周期".into()));
        }
        records
            .labels
            .into_iter()
            .zip(ticks.chunks_exact(2))
            .map(|(label, pair)| {
                if pair[1] < pair[0] {
                    return Err(GpuError::Readback(format!("{label} 的 GPU 时间戳逆序")));
                }
                let relative = |tick| {
                    Duration::try_from_secs_f64((tick - origin) as f64 * period * 1e-9)
                        .map_err(|err| GpuError::Readback(err.to_string()))
                };
                Ok(GpuPassTiming {
                    label,
                    start: relative(pair[0])?,
                    end: relative(pair[1])?,
                })
            })
            .collect()
    }

    fn read_timestamps(&self, queries: &wgpu::QuerySet, size: u32) -> Result<Vec<u64>, GpuError> {
        let bytes = u64::from(size) * 8;
        let resolve = self.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-timestamp-resolve"),
            size: bytes,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = self.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-timestamp-readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("xgc-timestamp-readback-encoder"),
            });
        encoder.resolve_query_set(queries, 0..size, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, bytes);
        self.queue().submit(Some(encoder.finish()));
        let data = self.map_readback(&readback)?;
        let ticks = data
            .chunks_exact(8)
            .map(|tick| u64::from_le_bytes(tick.try_into().unwrap()))
            .collect();
        drop(data);
        readback.unmap();
        Ok(ticks)
    }
}
