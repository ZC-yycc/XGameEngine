//! 渲染宿主在帧间安装可信作者函数。刚体、蒙皮管线和时间历史整组切换。

use super::{hdr::HDR_FORMAT, GpuContext, Renderer};
use crate::{
    instanced::InstanceCache, surface::SurfaceProgram, texture_bind::TextureBinding,
    InstancedPipeline,
};

/// 最近一次项目材质更新。各阶段为 CPU 墙钟时间，上传含提交，不含等待 GPU 完成。
#[derive(Clone, Copy, Default, Debug, serde::Serialize)]
pub struct MaterialUpdateStats {
    pub read_us: u64,
    pub validate_us: u64,
    pub decode_us: u64,
    pub upload_us: u64,
    pub pipeline_us: u64,
    pub decoded_layers: usize,
    pub uploaded_bytes: u64,
    pub shared_arrays: usize,
    pub copied_layers: usize,
}

impl Renderer {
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
        if self.host_surface && self.cache.instanced.source() == Some(source) {
            return Ok(false);
        }
        let program = SurfaceProgram::compile(label, source)?;
        self.install_surface(context, label, program)?;
        self.host_surface = true;
        self.surface_maps = None;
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
            program.maps,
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
            program.maps,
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
        self.surface_maps = None;
        self.cache.instanced = InstanceCache::default();
        self.skinned = None;
        self.project_surfaces = 0;
        self.surface_changed();
    }

    pub(super) fn ensure_project_surfaces(&mut self, context: &GpuContext) -> Result<(), String> {
        let count = self.surface_maps.as_ref().map_or(0, |maps| maps.count);
        let sources_changed = self.project_surfaces != self.meshes.materials.sources.len();
        let maps_changed = count != self.meshes.materials.maps.rows().len();
        if self.host_surface || (!sources_changed && !maps_changed) {
            return Ok(());
        }
        self.material_stats = MaterialUpdateStats::default();
        let mut next = std::mem::take(&mut self.meshes.materials);
        let result = self.update_project(context, &next, sources_changed, maps_changed);
        if result.is_err() {
            next.discard_uninstalled(self.project_surfaces, count);
            self.static_draw_cache = None;
            self.prefetch_scan.invalidate();
        }
        self.meshes.materials = next;
        result
    }

    fn update_project(
        &mut self,
        context: &GpuContext,
        next: &crate::assets::Materials,
        sources_changed: bool,
        maps_changed: bool,
    ) -> Result<(), String> {
        if self.host_surface {
            return crate::validate_project_surfaces(&next.sources, &next.maps);
        }
        let mapped = !next.maps.rows().is_empty();
        let recompile = sources_changed || mapped != self.surface_maps.is_some();
        if recompile && next.sources.is_empty() && !mapped {
            self.remove_surfaces();
            return Ok(());
        }
        let start = std::time::Instant::now();
        let program = if recompile {
            Some(SurfaceProgram::project(&next.sources, mapped)?)
        } else {
            None
        };
        self.material_stats.validate_us = start.elapsed().as_micros() as u64;
        // 新贴图与管线全部就绪才提交。数据变化不会使 WGSL 重新编译。
        let staged = if mapped && (maps_changed || self.surface_maps.is_none()) {
            let textures = self
                .textures
                .get_or_insert_with(|| TextureBinding::new(context));
            Some(crate::surface_maps::GpuMaps::upload(
                context,
                textures,
                &next.maps,
                &mut self.material_stats,
            )?)
        } else {
            None
        };
        if let Some(program) = program {
            let start = std::time::Instant::now();
            self.install_surface(context, "项目材质", program)?;
            self.material_stats.pipeline_us = start.elapsed().as_micros() as u64;
            self.project_surfaces = next.sources.len();
        }
        if !mapped {
            self.surface_maps = None;
        } else if let Some(maps) = staged {
            self.surface_maps = Some(maps);
        }
        Ok(())
    }

    /// 帧间同步重读本渲染器已使用的材质与源码。解析或管线创建失败时不替换当前内容。
    pub fn reload_project_materials(&mut self, context: &GpuContext) -> Result<bool, String> {
        self.material_stats = MaterialUpdateStats::default();
        let start = std::time::Instant::now();
        let next = self.meshes.materials.reload(&self.meshes.reader.paths)?;
        self.material_stats.read_us = start.elapsed().as_micros() as u64;
        self.replace_materials(context, next)
    }

    /// 可在关卡加载阶段预热已知材质。失败时不发布任何新材质。
    pub fn preload_project_materials(
        &mut self,
        context: &GpuContext,
        refs: &[&str],
    ) -> Result<bool, String> {
        self.material_stats = MaterialUpdateStats::default();
        let start = std::time::Instant::now();
        let mut next = self.meshes.materials.clone();
        next.preload(&self.meshes.reader.paths, refs.iter().copied())?;
        self.material_stats.read_us = start.elapsed().as_micros() as u64;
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
        let sources_changed = next.sources != self.meshes.materials.sources
            || self.project_surfaces != next.sources.len();
        let maps_changed = next.maps != self.meshes.materials.maps;
        self.update_project(context, &next, sources_changed, maps_changed)?;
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
