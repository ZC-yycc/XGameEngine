//! 同一视口提交的同步读取、并行解码和 GPU 缓冲上传。只存各段合计与最慢资源，
//! 工作线程可能重叠，不能将耗时相加当成帧的墙钟时间。
use super::Renderer;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelTiming {
    pub count: u32,
    pub total: Duration,
    pub peak: Duration,
    pub model: String,
    #[serde(skip)]
    pub source: Option<std::path::PathBuf>,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelTimings {
    pub read: ModelTiming,
    pub decode: ModelTiming,
    pub upload: ModelTiming,
}

#[derive(Clone, Default)]
pub(crate) struct Probe(Option<Arc<Mutex<ModelTimings>>>);

impl Probe {
    pub(crate) fn start(&self) -> Option<Instant> {
        self.0.as_ref().map(|_| Instant::now())
    }
    pub(crate) fn record(
        &self,
        start: Option<Instant>,
        model: &str,
        source: Option<&std::path::Path>,
        stage: impl FnOnce(&mut ModelTimings) -> &mut ModelTiming,
    ) {
        let (Some(start), Some(shared)) = (start, &self.0) else {
            return;
        };
        let duration = start.elapsed();
        let mut timings = shared.lock().unwrap();
        let row = stage(&mut timings);
        if row.count == 0 || duration > row.peak {
            row.model = model.into();
            row.source = source.map(std::path::Path::to_path_buf);
            row.peak = duration;
        }
        row.count += 1;
        row.total += duration;
    }
}

impl Renderer {
    pub fn begin_model_timings(&mut self) {
        let probe = Probe(Some(Default::default()));
        self.meshes.reader.probe = probe.clone();
        self.gpu_meshes.probe = probe.clone();
        self.skin_meshes.probe = probe;
    }

    pub fn finish_model_timings(&mut self) -> Option<ModelTimings> {
        self.gpu_meshes.probe = Probe::default();
        self.skin_meshes.probe = Probe::default();
        let shared = self.meshes.reader.probe.0.take()?;
        let mut guard = shared.lock().unwrap();
        Some(std::mem::take(&mut *guard))
    }
}
