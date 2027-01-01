//! 渲染宿主在帧间安装可信作者函数。刚体、蒙皮管线和时间历史整组切换。

use super::{
    material_stage::{Request, Stage},
    GpuContext, Renderer,
};
use crate::{assets::Materials, instanced::InstanceCache, surface::SurfaceProgram};

/// 最近一次项目材质更新。各阶段为 CPU 墙钟时间，上传含提交，不含等待 GPU 完成。
#[derive(Clone, Copy, Default, Debug, serde::Serialize)]
pub struct MaterialUpdateStats {
    pub read_us: u64,
    pub validate_us: u64,
    pub decode_us: u64,
    pub upload_us: u64,
    pub pipeline_us: u64,
    /// 本次项目更新切回已通过校验的整组管线。仅改参数、贴图或维持原状时两项均为假。
    pub variant_hit: bool,
    /// 项目更新成功创建了新的刚体和蒙皮管线。
    pub variant_compiled: bool,
    /// 本次上传用到的解码层，包括已在后台提前解码的层。decode_us 只计当前更新线程。
    pub decoded_layers: usize,
    pub prefetched_layers: usize,
    pub prefetched_source_bytes: u64,
    pub prefetched_decode_us: u64,
    pub uploaded_bytes: u64,
    pub shared_arrays: usize,
    pub copied_layers: usize,
}

impl Renderer {
    /// 在首次绘制前合并沿线表面函数，延迟读取纹理。切场时传入新目录，原目录复用同一个 Arc。
    /// 本次绘制仍按实际模型和材质建表。拒绝无效目录时保持先前已安装的管线。
    pub fn plan_project_materials(
        &mut self,
        materials: Option<&std::sync::Arc<[String]>>,
    ) -> Result<(), String> {
        if self.meshes.materials.planned(materials) {
            return Ok(());
        }
        let mut next = self.meshes.materials.clone();
        next.plan(
            &self.meshes.reader.paths,
            &materials.cloned().unwrap_or_default(),
        )?;
        self.material_worker.cancel();
        self.map_prefetch.cancel();
        self.meshes.materials = next;
        Ok(())
    }

    /// 在游戏绘制后提交下个邻域的提示，同一请求复用 Arc，撤回时传 None。
    /// 返回已就绪的候选图数。此调用不等待任务，也不提交 GPU 资源。
    pub fn prefetch_project_maps(&mut self, names: Option<&std::sync::Arc<[String]>>) -> usize {
        self.map_prefetch
            .request(&self.meshes.reader.paths, &self.meshes.materials, names)
    }

    pub fn material_update_stats(&self) -> MaterialUpdateStats {
        self.material_stats
    }

    /// 当前项目材质数组所有层和 mip 的逻辑字节数。不含驱动对齐、模型纹理和表缓冲。
    pub fn project_texture_bytes(&self) -> u64 {
        self.surface_maps
            .as_ref()
            .map_or(0, |maps| maps.texture_bytes)
    }

    /// 成功安装整组作者管线的次数，不含内置管线或采样数改变引起的重建。
    pub fn surface_installations(&self) -> u64 {
        self.surface_installations
    }

    /// 同步编译并安装此渲染器所有不透明模型的表面函数。label 用于来源诊断。
    /// 返回是否切换了管线。失败保留上一组，重复提交同一份源码不重编。
    /// 只接收宿主信任的 WGSL。调用时不要在同一设备上并发操作错误作用域。
    pub fn set_surface_shader(
        &mut self,
        context: &GpuContext,
        label: &str,
        source: &str,
    ) -> Result<bool, String> {
        let mut stage = self.material_stage(context)?;
        if self.host_surface && self.cache.instanced.source() == Some(source) {
            return Ok(false);
        }
        let program = SurfaceProgram::compile(label, source)?;
        stage.compile(context, label, program, None)?;
        stage.publish(self);
        self.host_surface = true;
        self.surface_maps = None;
        self.project_surfaces = 0;
        Ok(true)
    }

    /// 撤下宿主整帧覆盖，下次恢复项目材质和默认管线。
    pub fn clear_surface_shader(&mut self) -> bool {
        if !self.host_surface {
            return false;
        }
        self.host_surface = false;
        self.remove_surfaces();
        true
    }

    pub(super) fn remove_surfaces(&mut self) {
        self.surface_maps = None;
        self.cache.instanced = InstanceCache::default();
        self.skinned = None;
        self.project_surfaces = 0;
        self.surface_changed();
    }

    pub(super) fn ensure_project_surfaces(&mut self, context: &GpuContext) -> Result<(), String> {
        let count = self.surface_maps.as_ref().map_or(0, |maps| maps.count);
        let sources_changed = self.project_surfaces != self.meshes.materials.sources.len();
        let maps_changed = self.surface_maps.is_some() != self.meshes.materials.mapped()
            || count != self.meshes.materials.maps.rows().len();
        if self.host_surface || (!sources_changed && !maps_changed) {
            return Ok(());
        }
        self.material_stats = MaterialUpdateStats::default();
        let mut stage = self.material_stage(context)?;
        let mut next = std::mem::take(&mut self.meshes.materials);
        let result = stage
            .prepare(
                context,
                &next,
                sources_changed,
                maps_changed,
                Some(&mut self.map_prefetch),
                &mut self.material_stats,
            )
            .map(|()| stage.publish(self));
        if result.is_err() {
            next.discard_uninstalled(self.project_surfaces, count);
            self.static_draw_cache = None;
            self.prefetch_scan.invalidate();
        }
        self.meshes.materials = next;
        result
    }

    /// 帧间同步重读本渲染器已使用的材质与源码。解析或管线创建失败时不替换当前内容。
    pub fn reload_project_materials(&mut self, context: &GpuContext) -> Result<bool, String> {
        self.sync_materials(context, Request::Reload)
    }

    /// 可在关卡加载阶段预热已知材质。失败时不发布任何新材质。
    pub fn preload_project_materials(
        &mut self,
        context: &GpuContext,
        refs: &[&str],
    ) -> Result<bool, String> {
        self.sync_materials(
            context,
            Request::Preload(refs.iter().map(|s| s.to_string()).collect()),
        )
    }

    fn sync_materials(&mut self, context: &GpuContext, request: Request) -> Result<bool, String> {
        self.material_worker.cancel();
        self.map_prefetch.cancel();
        self.material_stats = MaterialUpdateStats::default();
        let stage = self.material_stage(context)?;
        let result = stage.run(
            context,
            &self.meshes.reader.paths,
            &self.meshes.materials,
            request,
            &mut self.material_stats,
        )?;
        Ok(self.publish_materials(result))
    }

    pub(super) fn publish_materials(&mut self, result: Option<(Materials, Stage)>) -> bool {
        let Some((next, stage)) = result else {
            return false;
        };
        let revision = self.surface_revision;
        stage.publish(self);
        self.meshes.materials = next;
        self.static_draw_cache = None;
        self.prefetch_scan.invalidate();
        if self.surface_revision == revision {
            self.surface_changed();
        }
        true
    }

    pub(super) fn surface_changed(&mut self) {
        self.surface_revision = self.surface_revision.wrapping_add(1);
        self.reset_taa_history();
    }
}
