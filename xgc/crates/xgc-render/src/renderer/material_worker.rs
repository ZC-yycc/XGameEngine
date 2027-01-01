//! 每渲染器至多一个后台任务和一个待处理请求。只在帧间轮询时切换，不在读取或编译期间借用渲染器。
use super::{
    material_stage::{Request, Stage},
    GpuContext, MaterialUpdateStats, Renderer,
};
use crate::assets::Materials;
use std::{
    sync::Arc,
    thread::{self, JoinHandle},
};

type Prepared = Result<Option<(Materials, Stage)>, String>;

struct Job {
    id: u64,
    revision: u64,
    count: usize,
    samples: u32,
    device: Arc<wgpu::Device>,
    handle: JoinHandle<(MaterialUpdateStats, Prepared)>,
}

#[derive(Default)]
pub(super) struct Worker {
    latest: u64,
    running: Option<Job>,
    queued: Option<Request>,
}

impl Worker {
    pub(super) fn cancel(&mut self) {
        self.latest = self.latest.wrapping_add(1);
        self.queued = None;
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(job) = self.running.take() {
            let _ = job.handle.join();
        }
    }
}

impl Renderer {
    /// 在后台重读、校验并构建已用材质。后发请求覆盖此前尚未发布的请求。
    /// 只使用受信项目。设备由渲染器复用，任务结束前宿主不能并发压入 GPU 错误作用域。
    pub fn request_material_reload(&mut self, context: &GpuContext) -> Result<u64, String> {
        self.request_materials(context, Request::Reload)
    }

    /// 后台预热。每个请求给出所需的完整预热集合，绘制引用这些材质前应等待发布。
    pub fn request_material_preload(
        &mut self,
        context: &GpuContext,
        refs: &[&str],
    ) -> Result<u64, String> {
        self.request_materials(
            context,
            Request::Preload(refs.iter().map(|s| s.to_string()).collect()),
        )
    }

    fn request_materials(&mut self, context: &GpuContext, request: Request) -> Result<u64, String> {
        if let Some(job) = &self.material_worker.running {
            if !std::ptr::eq(job.device.as_ref(), context.device()) {
                return Err("材质更新设备已改变，请重建渲染器".into());
            }
        }
        self.material_worker.cancel();
        self.map_prefetch.cancel();
        if self.material_worker.running.is_some() {
            self.material_worker.queued = Some(request);
        } else {
            self.start_material_job(context, request)?;
        }
        Ok(self.material_worker.latest)
    }

    fn start_material_job(&mut self, context: &GpuContext, request: Request) -> Result<(), String> {
        let stage = self.material_stage(context)?;
        let samples = stage.samples;
        let paths = self.meshes.reader.paths.clone();
        let base = self.meshes.materials.clone();
        let device = context.device_handle();
        let gpu = GpuContext::from_arc(
            device.clone(),
            context.queue_handle(),
            context.adapter_info().clone(),
            context.scene_sample_count(),
        );
        let handle = thread::Builder::new()
            .name("xgc-material".into())
            .spawn(move || {
                let mut stats = MaterialUpdateStats::default();
                let result = stage.run(&gpu, &paths, &base, request, &mut stats);
                (stats, result)
            })
            .map_err(|e| format!("无法启动材质更新：{e}"))?;
        self.material_worker.running = Some(Job {
            id: self.material_worker.latest,
            revision: self.surface_revision,
            count: self.meshes.materials.len(),
            samples,
            device,
            handle,
        });
        Ok(())
    }

    /// 每帧调用。返回最新完成的代次和是否有变化。无任务、仍在准备和已被取代均返回 None。
    /// 同步加载取消所有未发布请求。设备、采样数或材质集合改变时拒绝旧快照。
    pub fn poll_material_update(
        &mut self,
        context: &GpuContext,
    ) -> Option<(u64, Result<bool, String>)> {
        let worker = &mut self.material_worker;
        if !worker.running.as_ref()?.handle.is_finished() {
            return None;
        }
        let job = worker.running.take()?;
        let output = job.handle.join();
        let id = worker.latest;
        if !std::ptr::eq(job.device.as_ref(), context.device()) {
            worker.queued = None;
            return Some((id, Err("材质更新设备已改变，请重建渲染器".into())));
        }
        if job.id != id {
            drop(output);
            if let Some(request) = worker.queued.take() {
                if let Err(e) = self.start_material_job(context, request) {
                    return Some((id, Err(e)));
                }
            }
            return None;
        }
        if job.revision != self.surface_revision
            || job.count != self.meshes.materials.len()
            || job.samples != self.scene_sample_count(context)
        {
            return Some((id, Err("材质更新期间场景或采样数已改变，请重新请求".into())));
        }
        let result =
            output
                .map_err(|_| "材质后台任务异常".to_string())
                .and_then(|(stats, result)| {
                    self.material_stats = stats;
                    result.map(|prepared| self.publish_materials(prepared))
                });
        Some((id, result))
    }
}
