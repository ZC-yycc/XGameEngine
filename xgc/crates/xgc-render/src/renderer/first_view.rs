//! 大批次首帧有足够的 CPU 抽取工作，可以同时编译彼此独立的管线。
//! 只向线程借设备和布局。模型读取、错误顺序、阴影拟合和提交仍归绘制线程。

use super::hdr::{HdrStage, HDR_FORMAT};
use super::{
    static_draw_world, DrawList, GpuContext, GpuError, Mat4, MeshRenderer, Renderer, World,
};
use crate::camera::model_matrix;
use crate::env_map::EnvMapStage;
use crate::shadow::ShadowTarget;
use crate::shot::Bounds;
use crate::visibility::{Frustum, MIN_INSTANCES};
use std::sync::Arc;
use xgc_base::EntityId;
use xgc_world::GlobalTransform;

impl Renderer {
    /// 只探测第一种模型，不触碰磁盘、预取队列和 LRU。找不到可见实例时，
    /// 留给实际批次按需创建，避免空视口编译未使用的着色器变体。
    fn visible_variant(&self, world: &World, view: Mat4) -> Option<bool> {
        let frustum = Frustum::new(view);
        let mut first = None;
        let mut visible = None;
        world.for_each2::<MeshRenderer, GlobalTransform>(|_, mesh, transform| {
            if visible.is_some() || mesh.model.is_empty() {
                return;
            }
            let (model, geometry) = first.get_or_insert_with(|| {
                let builtin;
                let source = match self.meshes.resident(&mesh.model) {
                    Some(mesh) => Some(mesh),
                    None => {
                        builtin = crate::builtin_mesh(&mesh.model);
                        builtin.as_ref()
                    }
                };
                let geometry = source
                    .filter(|m| m.morph.is_none())
                    .and_then(|m| Some((Bounds::from_mesh(m)?, m.has_vertex_normals())));
                (mesh.model.as_str(), geometry)
            });
            if let Some((bounds, normals)) = geometry {
                if mesh.model == *model
                    && frustum.intersects(&bounds.transformed(model_matrix(transform)))
                {
                    visible = Some(*normals);
                }
            }
        });
        visible
    }

    pub(super) fn with_prepared_list<T>(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        (view, eye): (Mat4, [f32; 3]),
        selected: Option<EntityId>,
        render: impl FnOnce(&mut Self, Arc<DrawList>) -> Result<T, GpuError>,
    ) -> Result<T, GpuError> {
        // 稳态只查一次 HDR 目标。TAA 抖动在抽取成功后才推进，不能拿未抖动矩阵预判。
        let parallel = self.targets.hdr.is_none()
            && self.cache.instanced.is_empty()
            && !self.taa.is_enabled()
            && world.count::<MeshRenderer>() >= MIN_INSTANCES
            && static_draw_world(world);
        let Some(normals) = parallel
            .then(|| self.visible_variant(world, view))
            .flatten()
        else {
            let list = self.prepared_list(world, eye, selected)?;
            return render(self, list);
        };
        let pipeline = context.create_instanced_pipeline(
            HDR_FORMAT,
            true,
            self.textures.as_ref().unwrap().layout(),
            self.scene_sample_count(context),
        );
        let programs = Arc::clone(&pipeline.programs);
        let format = target.format();
        std::thread::scope(|scope| {
            // 线程资源不足时，未创建的阶段仍由正常的按需入口补齐。
            // 主通道与阴影、实例上传重叠；共享的 OnceLock 负责在真正绑定时会合。
            let _compile = std::thread::Builder::new().spawn_scoped(scope, move || {
                programs.for_mesh(context.device(), normals);
            });
            // 阴影尺寸要等拟合结果，先用无投影时的最小占位，实际绘制沿用 ensure_sizes。
            let shadow = std::thread::Builder::new()
                .spawn_scoped(scope, || ShadowTarget::new(context, [1; 2]));
            let env = std::thread::Builder::new().spawn_scoped(scope, || EnvMapStage::new(context));
            let hdr = std::thread::Builder::new().spawn_scoped(scope, || {
                let mut stage = HdrStage::new(context);
                stage.ensure_pipeline(context, format);
                stage
            });
            let list = self.prepared_list(world, eye, selected)?;
            self.shadow = shadow.ok().map(|job| job.join().unwrap());
            self.env_map = env.ok().map(|job| job.join().unwrap());
            self.targets.hdr = hdr.ok().map(|job| job.join().unwrap());
            self.cache.instanced.install(pipeline);
            render(self, list)
        })
    }
}
