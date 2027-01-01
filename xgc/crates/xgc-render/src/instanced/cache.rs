//! 首次流式预取和按需绘制共享同一个缓存槽。设备、贴图布局可以跨线程，
//! 帧目标、命令编码器和可变的实例数据始终留在绘制线程。

use super::{GpuContext, InstancedPipeline, TextureBinding};
use crate::surface::SurfaceProgram;
use std::sync::Arc;
use std::thread::{Builder, JoinHandle};

#[derive(Default)]
enum State {
    #[default]
    Empty,
    Preparing(JoinHandle<InstancedPipeline>),
    Ready(InstancedPipeline),
}

#[derive(Default)]
pub(crate) struct InstanceCache {
    state: State,
    surface: Option<Arc<SurfaceProgram>>,
}

impl InstanceCache {
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self.state, State::Empty)
    }

    pub(crate) fn custom(pipeline: InstancedPipeline, surface: Arc<SurfaceProgram>) -> Self {
        Self {
            state: State::Ready(pipeline),
            surface: Some(surface),
        }
    }

    pub(crate) fn source(&self) -> Option<&str> {
        self.surface.as_ref().map(|s| s.source.as_str())
    }

    pub(crate) fn skinned_source(&self) -> &str {
        self.surface
            .as_ref()
            .map_or(crate::skinned::SKINNED_WGSL, |s| s.skinned.as_str())
    }

    pub(crate) fn prepare(
        &mut self,
        context: &GpuContext,
        format: wgpu::TextureFormat,
        textures: &TextureBinding,
        sample_count: u32,
        normals: bool,
    ) {
        if !self.is_empty() {
            return;
        }
        let device = context.device_handle();
        let textures = textures.clone();
        // 建线程失败仍留空。下一次真实绘制由 get 同步创建，不能漏画。
        if let Ok(job) = Builder::new().name("xgc-instance".into()).spawn(move || {
            // 自定义表面在换代时已经就绪，只有内置管线会从空槽预取。
            let pipeline = InstancedPipeline::new(
                &device,
                format,
                true,
                textures.layout(),
                sample_count,
                super::INSTANCED_WGSL,
                false,
            );
            pipeline.programs.for_mesh(&device, normals);
            pipeline
        }) {
            self.state = State::Preparing(job);
        }
    }

    pub(crate) fn install(&mut self, pipeline: InstancedPipeline) {
        debug_assert!(self.is_empty());
        self.state = State::Ready(pipeline);
    }

    pub(super) fn get(
        &mut self,
        context: &GpuContext,
        format: wgpu::TextureFormat,
        textures: &TextureBinding,
        sample_count: u32,
    ) -> &mut InstancedPipeline {
        // 空帧不进入这里。拿到任务结果后仍按本帧的格式和采样数判定，预取期间可能改档。
        let matches_target = |p: &InstancedPipeline| {
            p.programs.format == format && p.programs.sample_count == sample_count
        };
        if !matches!(&self.state, State::Ready(p) if matches_target(p)) {
            let prepared = match std::mem::take(&mut self.state) {
                State::Preparing(job) => Some(job.join().unwrap()),
                _ => None,
            };
            let pipeline = prepared.filter(matches_target).unwrap_or_else(|| {
                let source = self
                    .surface
                    .as_ref()
                    .map_or(super::INSTANCED_WGSL, |s| s.instanced.as_str());
                InstancedPipeline::new(
                    context.device(),
                    format,
                    true,
                    textures.layout(),
                    sample_count,
                    source,
                    self.surface.as_ref().is_some_and(|s| s.maps),
                )
            });
            self.install(pipeline);
        }
        let State::Ready(pipeline) = &mut self.state else {
            unreachable!()
        };
        pipeline
    }
}

impl Drop for InstanceCache {
    fn drop(&mut self) {
        // 用户可能在首个模型出现前退出。不能把持有设备的线程留到下一个渲染器。
        if let State::Preparing(job) = std::mem::take(&mut self.state) {
            let _ = job.join();
        }
    }
}
