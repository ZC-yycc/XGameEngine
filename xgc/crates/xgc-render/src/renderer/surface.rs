//! 渲染宿主在帧间安装可信作者函数。刚体、蒙皮管线和时间历史整组切换。

use super::{hdr::HDR_FORMAT, GpuContext, Renderer};
use crate::{
    instanced::InstanceCache, surface::SurfaceProgram, texture_bind::TextureBinding,
    InstancedPipeline,
};

impl Renderer {
    /// 同步编译并安装此渲染器所有不透明模型的表面函数。label 用于来源诊断。
    /// 返回是否切换了管线。失败保留上一组，重复提交同一份源码不重编。
    /// 只接收宿主信任的 WGSL。调用时不要在同一设备上并发操作错误作用域。
    pub fn set_surface_shader(
        &mut self,
        context: &GpuContext,
        label: &str,
        source: &str,
    ) -> Result<bool, String> {
        if self.cache.instanced.source() == Some(source) {
            return Ok(false);
        }
        let program = SurfaceProgram::compile(label, source)?;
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
        self.surface_changed();
        Ok(true)
    }

    /// 撤下作者函数，下次按需建立内置管线。
    pub fn clear_surface_shader(&mut self) -> bool {
        if self.cache.instanced.source().is_none() {
            return false;
        }
        self.cache.instanced = InstanceCache::default();
        self.skinned = None;
        self.surface_changed();
        true
    }

    fn surface_changed(&mut self) {
        self.surface_revision = self.surface_revision.wrapping_add(1);
        self.reset_taa_history();
    }
}
