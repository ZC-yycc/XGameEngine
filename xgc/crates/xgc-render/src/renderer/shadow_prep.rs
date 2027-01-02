//! 阴影的每帧准备：方向光级联拟合 + 点光立方体计划，再把 draw list 画进深度图。
//!
//! 从 `renderer.rs` 按行数预算拆出：这里只做"这一帧要不要阴影、要的话怎么投"，
//! 画面合成与显示目标留在父模块。返回值带上本帧为阴影 pass 的蒙皮竞技场新建的
//! 缓冲数、以及点光六面画了多少次，让回归能在同一台机器上直接观测"没有退化成
//! 逐投射体建缓冲 / 点光阴影没接上"。

use crate::camera::{invert, sub, translate_input};
use crate::draw::DrawList;
use crate::gpu::{GpuContext, GpuError};
use crate::point_shadow::{self, PointShadow};
use crate::shadow::ShadowCascades;
use xgc_base::render_settings::shadow_map_sizes;
use xgc_world::World;

/// 一帧的阴影准备结果：方向光级联与点光立方体阴影互相独立（可以只有一种）。
pub(super) struct PreparedShadows {
    pub(super) cascades: Option<ShadowCascades>,
    pub(super) point: Option<PointShadow>,
    pub(super) stats: crate::shadow::ShadowStats,
    // 只在这一次 render_list 中有效。没有投影或跳过的条目不进入集合。
    pub(super) deformed: std::collections::HashSet<std::sync::Arc<str>>,
}

impl PreparedShadows {
    fn none(point: Option<PointShadow>) -> Self {
        Self {
            cascades: None,
            point,
            stats: crate::shadow::ShadowStats::default(),
            deformed: Default::default(),
        }
    }
}

impl super::Renderer {
    /// 按视口尺寸准备深度附件，并在模型预取之前创建共享贴图绑定。
    pub(super) fn ensure_frame_targets(
        &mut self,
        context: &GpuContext,
        size: [u32; 2],
    ) -> Result<(), GpuError> {
        self.ensure_depth(context, size[0], size[1])?;
        if self.textures.is_none() {
            self.textures = Some(crate::texture_bind::TextureBinding::new(context));
        }
        Ok(())
    }

    /// 没有可用方向光 / 点光 / 场景没有包围盒 / 相机矩阵不可逆时，对应那一种阴影为
    /// `None`（等于不投影）；两种都没有时整段跳过。
    pub(super) fn prepare_shadow(
        &mut self,
        context: &GpuContext,
        world: &World,
        list: &DrawList,
        cameras: super::CameraMatrices,
        camera_pos: [f32; 3],
        cascade_blend: f32,
    ) -> Result<PreparedShadows, GpuError> {
        self.markers.mark_shadow("begin");
        let environment = world.environment();
        let sun = crate::lights::primary_shadow_light(environment);
        let point = point_shadow::pick_light(environment);
        let sizes = shadow_map_sizes(
            self.shadow_resolution,
            sun.map_or(0, |light| light.shadow_resolution),
            point.map_or(0, |light| light.shadow_resolution),
            context.device().limits().max_texture_dimension_2d,
        );
        let mut prepared =
            PreparedShadows::none(point.map(|light| point_shadow::plan(light, sizes[1])));
        let static_cache_key = self.static_instance_key();
        let mut packed_casters = None;
        // 拟合需使用实际纹理尺寸，否则纹素吸附与采样会对不上。
        if let Some(light) = sun {
            let bounds = match self
                .static_draw_cache
                .as_ref()
                .and_then(|cache| cache.bounds)
            {
                Some(bounds) => Some(bounds),
                None => {
                    // 未分组时也只拟合本帧投射体，避免取景路径把超距分区同步读进缓存。
                    let bounds = match self.visibility.scene_bounds().or_else(|| {
                        let cache = self.static_draw_cache.as_mut()?;
                        cache.models.rigid.as_ref()?;
                        let mut casters = self
                            .shadow
                            .as_mut()
                            .map(crate::shadow::ShadowTarget::take_casters)
                            .unwrap_or_default();
                        let bounds = cache.models.pack_and_bound(
                            &self.meshes,
                            list,
                            (&mut cache.instances, &mut casters),
                            &mut cache.caster_chunks,
                            &self.workers,
                            self.markers.packing(),
                        )?;
                        cache.instance_state = super::rigid::InstanceState::Full;
                        packed_casters = Some(casters);
                        Some(bounds)
                    }) {
                        Some(bounds) => Some(bounds),
                        None => crate::shot::model_bounds(world, &mut self.meshes, Some(list))
                            .map_err(|err| GpuError::Mesh(err.to_string()))?,
                    };
                    if let Some(cache) = self.static_draw_cache.as_mut() {
                        cache.bounds = bounds;
                    }
                    bounds
                }
            };
            self.markers.mark_shadow("bounds");
            if let Some(bounds) = bounds {
                // 用相机相对坐标拟合，避免逆投影的远端切片随局部原点漂移。输出仍供邻域中的投射体使用。
                let eye = camera_pos.map(f64::from);
                if let Some(inverse) = invert(translate_input(cameras.shadow, eye)) {
                    let anchor = world.origin().relative_to(xgc_world::WorldCell::ZERO);
                    let centered = crate::shot::Bounds {
                        min: sub(bounds.min, camera_pos),
                        max: sub(bounds.max, camera_pos),
                    };
                    prepared.cascades = crate::shadow::cascade_shadow_matrices(
                        std::array::from_fn(|i| anchor[i] + eye[i]),
                        inverse,
                        [0.; 3],
                        light.normalized_direction(),
                        &centered,
                        sizes[0],
                        crate::shadow::SHADOW_CASCADES,
                        // 级间混合开着时每级（非第 0 级）近端要多铺一段，切分前的混合带
                        // 才在两级里都采得到。
                        cascade_blend,
                    );
                    if let Some(cascades) = prepared.cascades.as_mut() {
                        for shadow in &mut cascades.view_proj[..cascades.count] {
                            *shadow = translate_input(*shadow, eye.map(|v| -v));
                        }
                    }
                }
            }
        }
        self.markers.mark_shadow("fit");
        // 暂无投影时保留已分配的尺寸。首帧没有投影只需 1×1，占位即可满足固定绑定布局。
        let previous = self
            .shadow
            .as_ref()
            .map_or([1; 2], crate::shadow::ShadowTarget::sizes);
        let sizes = [
            if prepared.cascades.is_some() {
                sizes[0]
            } else {
                previous[0]
            },
            if prepared.point.is_some() {
                sizes[1]
            } else {
                previous[1]
            },
        ];
        if let Some(cascades) = prepared.cascades.as_ref() {
            // 仅对已完整拟合并写出实例流的分组刚体使用整层和分段判空。
            // 单网格组剔除、形变和小批次沿用各自的索引与投射规则。
            let rigid = self
                .static_draw_cache
                .as_ref()
                .filter(|cache| {
                    list.len() >= crate::visibility::MIN_INSTANCES
                        && !cache.caster_chunks.is_empty()
                })
                .and_then(|cache| {
                    Some(crate::visibility::RigidCasters {
                        scene: cache.bounds?,
                        groups: cache.models.rigid.as_deref()?,
                        chunks: &cache.caster_chunks,
                    })
                });
            self.visibility.shadows(
                context,
                cascades,
                rigid,
                // 多采样边缘的像素中心可能在三角形外，不能假定接影插值位于场景盒内。
                (self.scene_sample_count(context) == 1).then_some(
                    crate::visibility::ReceiverView {
                        camera: cameras.scene,
                        size: sizes[0],
                        softness: self.shadow_settings.softness,
                    },
                ),
                self.markers.packing(),
            );
            if let Some(rigid) = rigid {
                self.visibility.mixed_camera(context, cameras.scene, &rigid);
            }
        }
        let target = self
            .shadow
            .get_or_insert_with(|| crate::shadow::ShadowTarget::new(context, sizes));
        target.ensure_sizes(context, sizes);
        self.markers.mark_shadow("targets");
        if prepared.cascades.is_none() && prepared.point.is_none() {
            return Ok(prepared);
        }
        // 蒙皮投射体的 palette / model 并进阴影自己的竞技场，所以这里要可变的 target。
        let mut sources = crate::shadow_skin::CasterSources {
            deformed: &mut prepared.deformed,
            packed_casters,
            rigid_groups: self
                .static_draw_cache
                .as_ref()
                .and_then(|c| c.models.rigid.as_deref()),
            markers: &mut self.markers,
            visibility: &self.visibility,
            meshes: &mut self.meshes,
            gpu_meshes: &mut self.gpu_meshes,
            skin_meshes: &mut self.skin_meshes,
            textures: self.textures.as_ref().unwrap(),
        };
        prepared.stats = target
            .render(
                context,
                prepared.cascades.as_ref(),
                prepared.point.as_ref(),
                &list.items,
                &mut sources,
                static_cache_key,
            )
            .map_err(GpuError::Pipeline)?;
        Ok(prepared)
    }
}
