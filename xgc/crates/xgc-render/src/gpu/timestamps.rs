//! 可选的 GPU 时间戳采集。每个已接线的 pass 占两个独立槽，整批提交结束后才回读。

use std::sync::Mutex;
use std::time::Duration;

use super::{GpuContext, GpuError};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GpuPassTiming {
    // 采样仍借用渲染器常量，离线读取时由报告持有名称。
    pub label: std::borrow::Cow<'static, str>,
    /// 相对于本批最早时间戳的设备时钟。不同 pass 的区间可以重叠。
    pub start: Duration,
    pub end: Duration,
}

pub(super) struct TimestampCapture {
    queries: wgpu::QuerySet,
    max_passes: u32,
    records: Mutex<Records>,
}

struct Records {
    labels: Vec<&'static str>,
    overflow: bool,
}

impl GpuContext {
    /// 采集已接线的生产 pass，含阴影、实例化、空场景清屏、MSAA resolve 和色调映射。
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
        if !(1..=wgpu::QUERY_SET_MAX_QUERIES / 2).contains(&max_passes) {
            return Err(GpuError::Readback(format!(
                "GPU pass 采集数量越界：{max_passes}"
            )));
        }
        self.timestamps = Some(TimestampCapture {
            queries: self.device().create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("xgc-pass-timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: max_passes * 2,
            }),
            max_passes,
            records: Mutex::new(Records {
                labels: Vec::with_capacity(max_passes as usize),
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
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &capture.queries,
            beginning_of_pass_write_index: Some(pass * 2),
            end_of_pass_write_index: Some(pass * 2 + 1),
        })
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
        let ticks = self.read_timestamps(&capture.queries, records.labels.len() as u32 * 2)?;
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
                    label: label.into(),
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
