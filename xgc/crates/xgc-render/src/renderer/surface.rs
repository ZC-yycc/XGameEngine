//! 渲染宿主在帧间安装可信作者函数。刚体、蒙皮管线和时间历史整组切换。

use super::{hdr::HDR_FORMAT, GpuContext, Renderer};
use crate::{
    instanced::InstanceCache, surface::SurfaceProgram, texture_bind::TextureBinding,
    InstancedPipeline,
};

impl Renderer {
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
        if self.host_surface && self.cache.instanced.source() == Some(source) {
            return Ok(false);
        }
        let program = SurfaceProgram::compile(label, source)?;
        self.install_surface(context, label, program)?;
        self.host_surface = true;
        self.project_surfaces = 0;
        Ok(true)
    }

    fn install_surface(
        &mut self,
        context: &GpuContext,
        label: &str,
        program: SurfaceProgram,
    ) -> Result<(), String> {
        let samples = self.scene_sample_count(context);
        let textures = self
            .textures
            .get_or_insert_with(|| TextureBinding::new(context));
        let device = context.device();
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let instances = InstancedPipeline::new(
            device,
            HDR_FORMAT,
            true,
            textures.layout(),
            samples,
            &program.instanced,
        );
        for normals in [false, true] {
            instances.programs.for_mesh(device, normals);
        }
        let skinned = context.create_skinned_pipeline(
            HDR_FORMAT,
            true,
            textures.layout(),
            samples,
            &program.skinned,
        );
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(format!("{label} 管线验证失败：{error}"));
        }
        self.cache.instanced = InstanceCache::custom(instances, program);
        self.skinned = Some((HDR_FORMAT, samples, skinned));
        self.surface_installations = self.surface_installations.wrapping_add(1);
        self.surface_changed();
        Ok(())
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

    fn remove_surfaces(&mut self) {
        self.cache.instanced = InstanceCache::default();
        self.skinned = None;
        self.project_surfaces = 0;
        self.surface_changed();
    }

    pub(super) fn ensure_project_surfaces(&mut self, context: &GpuContext) -> Result<(), String> {
        let sources = &self.meshes.materials.sources;
        if self.host_surface || self.project_surfaces == sources.len() {
            return Ok(());
        }
        let len = sources.len();
        let result = SurfaceProgram::project(sources)
            .and_then(|program| self.install_surface(context, "项目材质", program));
        if let Err(error) = result {
            self.meshes
                .materials
                .discard_uninstalled(self.project_surfaces);
            self.static_draw_cache = None;
            self.prefetch_scan.invalidate();
            return Err(error);
        }
        self.project_surfaces = len;
        Ok(())
    }

    /// 帧间同步重读本渲染器已使用的材质与源码。解析或管线创建失败时不替换当前内容。
    pub fn reload_project_materials(&mut self, context: &GpuContext) -> Result<bool, String> {
        let next = self.meshes.materials.reload(&self.meshes.reader.paths)?;
        self.replace_materials(context, next)
    }

    /// 可在关卡加载阶段预热已知材质。失败时不发布任何新材质。
    pub fn preload_project_materials(
        &mut self,
        context: &GpuContext,
        refs: &[&str],
    ) -> Result<bool, String> {
        let mut next = self.meshes.materials.clone();
        next.preload(&self.meshes.reader.paths, refs.iter().copied())?;
        self.replace_materials(context, next)
    }

    fn replace_materials(
        &mut self,
        context: &GpuContext,
        next: crate::assets::Materials,
    ) -> Result<bool, String> {
        if next == self.meshes.materials {
            return Ok(false);
        }
        let revision = self.surface_revision;
        if next.sources != self.meshes.materials.sources {
            if next.sources.is_empty() {
                if !self.host_surface {
                    self.remove_surfaces();
                }
            } else {
                let program = SurfaceProgram::project(&next.sources)?;
                if !self.host_surface {
                    self.install_surface(context, "项目材质", program)?;
                    self.project_surfaces = next.sources.len();
                }
            }
        }
        self.meshes.materials = next;
        self.static_draw_cache = None;
        self.prefetch_scan.invalidate();
        if self.surface_revision == revision {
            self.surface_changed();
        }
        Ok(true)
    }

    fn surface_changed(&mut self) {
        self.surface_revision = self.surface_revision.wrapping_add(1);
        self.reset_taa_history();
    }
}
