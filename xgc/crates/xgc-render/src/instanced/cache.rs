//! 首次流式预取和按需绘制共享同一个缓存槽。设备、贴图布局可以跨线程，
//! 帧目标、命令编码器和可变的实例数据始终留在绘制线程。

use super::{GpuContext, InstancedPipeline, TextureBinding};
use std::thread::{Builder, JoinHandle};

#[derive(Default)]
enum State {
    #[default]
    Empty,
    Preparing(JoinHandle<InstancedPipeline>),
    Ready(InstancedPipeline),
}

#[derive(Default)]
pub(crate) struct InstanceCache(State);

impl InstanceCache {
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self.0, State::Empty)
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
            let pipeline =
                InstancedPipeline::new(&device, format, true, textures.layout(), sample_count);
            pipeline.programs.for_mesh(&device, normals);
            pipeline
        }) {
            self.0 = State::Preparing(job);
        }
    }

    pub(crate) fn install(&mut self, pipeline: InstancedPipeline) {
        debug_assert!(self.is_empty());
        self.0 = State::Ready(pipeline);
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
        if !matches!(&self.0, State::Ready(p) if matches_target(p)) {
            let prepared = match std::mem::take(&mut self.0) {
                State::Preparing(job) => Some(job.join().unwrap()),
                _ => None,
            };
            self.install(prepared.filter(matches_target).unwrap_or_else(|| {
                context.create_instanced_pipeline(format, true, textures.layout(), sample_count)
            }));
        }
        let State::Ready(pipeline) = &mut self.0 else {
            unreachable!()
        };
        pipeline
    }
}

impl Drop for InstanceCache {
    fn drop(&mut self) {
        // 用户可能在首个模型出现前退出。不能把持有设备的线程留到下一个渲染器。
        if let State::Preparing(job) = std::mem::take(&mut self.0) {
            let _ = job.join();
        }
    }
}
