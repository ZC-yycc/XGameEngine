//! 可在宿主或后台执行的不可见候选。GPU 校验、纹理与两种管线全部成功才允许发布。
use super::{hdr::HDR_FORMAT, GpuContext, MaterialUpdateStats, Renderer, SkinnedPipeline};
use crate::{
    assets::Materials, instanced::InstanceCache, surface::SurfaceProgram, surface_maps::GpuMaps,
    texture_bind::TextureBinding, InstancedPipeline,
};
use std::time::Instant;
use xgc_asset::AssetPaths;

pub(super) struct Stage {
    pub(super) samples: u32,
    host: bool,
    sources: usize,
    textures: TextureBinding,
    maps: Option<GpuMaps>,
    change: PipelineChange,
}

enum PipelineChange {
    Keep,
    Remove,
    Replace(Box<(InstanceCache, SkinnedPipeline)>),
}

pub(super) enum Request {
    Reload,
    Preload(Vec<String>),
}

impl Renderer {
    pub(super) fn material_stage(&mut self, context: &GpuContext) -> Stage {
        Stage {
            samples: self.scene_sample_count(context),
            host: self.host_surface,
            sources: self.project_surfaces,
            textures: self
                .textures
                .get_or_insert_with(|| TextureBinding::new(context))
                .clone(),
            maps: self.surface_maps.clone(),
            change: PipelineChange::Keep,
        }
    }
}

impl Stage {
    pub(super) fn run(
        mut self,
        context: &GpuContext,
        paths: &AssetPaths,
        base: &Materials,
        request: Request,
        stats: &mut MaterialUpdateStats,
    ) -> Result<Option<(Materials, Self)>, String> {
        let start = Instant::now();
        let result = match request {
            Request::Reload => base.reload(paths),
            Request::Preload(refs) => {
                let mut next = base.clone();
                next.preload(paths, refs.iter().map(String::as_str))
                    .map(|()| next)
            }
        };
        stats.read_us = start.elapsed().as_micros() as u64;
        let mut next = result?;
        // CPU 缓存可能先于渲染器加载，也可能刚撤下整帧覆盖。预热还要核对已安装的 GPU 状态。
        let missing_maps = self.maps.is_some() != next.mapped()
            || self.maps.as_ref().map_or(0, |maps| maps.count) != next.maps.rows().len();
        let missing_sources = self.sources != next.sources.len();
        if (self.host || (!missing_maps && !missing_sources)) && next == *base {
            return Ok(None);
        }
        let sources_changed = missing_sources || next.sources != base.sources;
        let maps_changed = missing_maps || next.maps != base.maps;
        // 只有程序或参数改变时，沿用原始压缩数据的共享句柄。
        if !maps_changed {
            next.maps = base.maps.clone();
        }
        self.prepare(context, &next, sources_changed, maps_changed, None, stats)?;
        Ok(Some((next, self)))
    }

    pub(super) fn prepare(
        &mut self,
        context: &GpuContext,
        next: &Materials,
        sources_changed: bool,
        maps_changed: bool,
        prefetch: Option<&mut crate::surface_maps::MapPrefetch>,
        stats: &mut MaterialUpdateStats,
    ) -> Result<(), String> {
        if self.host {
            return crate::validate_project_surfaces(&next.sources, &next.maps);
        }
        let mapped = next.mapped();
        let recompile = sources_changed || mapped != self.maps.is_some();
        if recompile && next.sources.is_empty() && !mapped {
            self.change = PipelineChange::Remove;
            return Ok(());
        }
        let program = if recompile {
            let start = Instant::now();
            let result = SurfaceProgram::project(&next.sources, mapped);
            stats.validate_us = start.elapsed().as_micros() as u64;
            Some(result?)
        } else {
            None
        };
        if mapped && (maps_changed || self.maps.is_none()) {
            self.maps = Some(GpuMaps::upload(
                context,
                &self.textures,
                &next.maps,
                self.maps.as_ref(),
                prefetch,
                stats,
            )?);
        } else if !mapped {
            self.maps = None;
        }
        if let Some(program) = program {
            let start = Instant::now();
            let result = self.compile(context, "项目材质", program);
            stats.pipeline_us = start.elapsed().as_micros() as u64;
            result?;
            self.sources = next.sources.len();
        }
        Ok(())
    }

    pub(super) fn compile(
        &mut self,
        context: &GpuContext,
        label: &str,
        program: SurfaceProgram,
    ) -> Result<(), String> {
        let device = context.device();
        let samples = self.samples;
        let layout = self.textures.layout();
        let pipelines = context.checked_creation(&format!("{label} 管线"), || {
            let instances = InstancedPipeline::new(
                device,
                HDR_FORMAT,
                true,
                layout,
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
                layout,
                samples,
                &program.skinned,
                program.maps,
            );
            Ok(Box::new((
                InstanceCache::custom(instances, program),
                skinned,
            )))
        })?;
        self.change = PipelineChange::Replace(pipelines);
        Ok(())
    }

    pub(super) fn publish(self, renderer: &mut Renderer) {
        renderer.surface_maps = self.maps;
        match self.change {
            PipelineChange::Keep => {}
            PipelineChange::Remove => renderer.remove_surfaces(),
            PipelineChange::Replace(pair) => {
                let (instances, skinned) = *pair;
                renderer.cache.instanced = instances;
                renderer.skinned = Some((HDR_FORMAT, self.samples, skinned));
                renderer.project_surfaces = self.sources;
                renderer.surface_installations = renderer.surface_installations.wrapping_add(1);
                renderer.surface_changed();
            }
        }
    }
}
