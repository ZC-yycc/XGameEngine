//! 可在宿主或后台执行的不可见候选。GPU 校验、纹理与两种管线全部成功才允许发布。
use super::{hdr::HDR_FORMAT, GpuContext, MaterialUpdateStats, Renderer, SkinnedPipeline};
use crate::{
    assets::Materials, instanced::InstanceCache, surface::SurfaceProgram, surface_maps::GpuMaps,
    texture_bind::TextureBinding, InstancedPipeline,
};
use std::{sync::Arc, time::Instant};
use xgc_asset::AssetPaths;

// 固定 HDR、深度和用户接口。设备和纹理布局归当前 Renderer 独占。
// 只缓存不可变程序，避免把各版本的实例、骨骼、模型缓冲和贴图常驻。
const MAX_VARIANTS: usize = 4;

struct Entry {
    sources: Vec<(String, String)>,
    samples: u32,
    program: Arc<SurfaceProgram>,
    instances: Arc<crate::instanced::InstanceVariants>,
    skinned: Arc<crate::skinned::SkinnedProgram>,
}

/// 后台只变更自己的顺序，成功发布时才替换渲染器的最近使用列表。
#[derive(Clone, Default)]
pub(super) struct Variants(Vec<Arc<Entry>>);

pub(super) struct Stage {
    pub(super) samples: u32,
    host: bool,
    sources: usize,
    textures: TextureBinding,
    variants: Variants,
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
    pub(super) fn material_stage(&mut self, context: &GpuContext) -> Result<Stage, String> {
        let samples = self.scene_sample_count(context);
        let textures = self
            .textures
            .get_or_insert_with(|| TextureBinding::new(context));
        if !textures.belongs_to(context) {
            return Err("材质更新设备已改变，请重建渲染器".into());
        }
        Ok(Stage {
            samples,
            host: self.host_surface,
            sources: self.project_surfaces,
            textures: textures.clone(),
            variants: self.surface_variants.clone(),
            maps: self.surface_maps.clone(),
            change: PipelineChange::Keep,
        })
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
        let hit = if recompile {
            self.variants.0.iter().position(|v| {
                v.samples == self.samples && v.program.maps == mapped && v.sources == next.sources
            })
        } else {
            None
        };
        let program = if recompile && hit.is_none() {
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
        if let Some(index) = hit {
            let entry = self.variants.0.remove(index);
            let instances = InstancedPipeline::from_programs(entry.instances.clone());
            self.change = PipelineChange::Replace(Box::new((
                InstanceCache::custom(instances, entry.program.clone()),
                SkinnedPipeline::from_program(context, entry.skinned.clone()),
            )));
            self.variants.0.push(entry);
            stats.variant_hit = true;
        } else if let Some(program) = program {
            let start = Instant::now();
            let result = self.compile(context, "项目材质", program, Some(&next.sources));
            stats.pipeline_us = start.elapsed().as_micros() as u64;
            result?;
            stats.variant_compiled = true;
        }
        self.sources = next.sources.len();
        Ok(())
    }

    pub(super) fn compile(
        &mut self,
        context: &GpuContext,
        label: &str,
        program: SurfaceProgram,
        sources: Option<&[(String, String)]>,
    ) -> Result<(), String> {
        let device = context.device();
        let samples = self.samples;
        let layout = self.textures.layout();
        let (instances, skinned) = context.checked_creation(&format!("{label} 管线"), || {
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
            Ok((instances, skinned))
        })?;
        let program = Arc::new(program);
        if let Some(sources) = sources {
            if self.variants.0.len() == MAX_VARIANTS {
                self.variants.0.remove(0);
            }
            self.variants.0.push(Arc::new(Entry {
                sources: sources.to_vec(),
                samples,
                program: program.clone(),
                instances: instances.programs.clone(),
                skinned: skinned.program.clone(),
            }));
        }
        self.change = PipelineChange::Replace(Box::new((
            InstanceCache::custom(instances, program),
            skinned,
        )));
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
                renderer.surface_variants = self.variants;
                renderer.surface_installations = renderer.surface_installations.wrapping_add(1);
                renderer.surface_changed();
            }
        }
    }
}
