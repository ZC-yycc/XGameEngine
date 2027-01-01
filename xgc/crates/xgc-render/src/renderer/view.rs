//! 运行视口、编辑视口和截图共用场景、后处理与 HUD 阶段。

use xgc_asset::localization::GameText;
use xgc_base::EntityId;
use xgc_world::World;

use crate::camera::{camera_view_projection_with_eye, game_view_projection, Mat4, IDENTITY};
use crate::gpu::{GpuContext, GpuError};
use crate::visibility::CameraSource;

use super::{CameraMatrices, RenderStats, Renderer};

/// 各视口独立选择，数值对应 scene_shading.wgsl 的 light_count.y。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SceneShading {
    #[default]
    Lit = 0,
    BaseColor = 1,
    Normals = 2,
    Metallic = 3,
    Roughness = 4,
    UvChecker = 5,
}

pub struct SceneView<'a> {
    pub texture: &'a wgpu::Texture,
    pub camera: (Mat4, [f32; 3]),
    pub shading: SceneShading,
    pub selected: Option<EntityId>,
    /// 仅观察机位使用。游戏相机和独立相机预览不继承编辑器状态。
    pub hidden: Option<&'a std::collections::HashSet<EntityId>>,
    /// 属性栏单独重播的粒子仅覆盖这一视图，不能送入游戏相机。
    pub preview_particles: Option<&'a [xgc_world::ParticleQuad]>,
}

impl<'a> SceneView<'a> {
    pub fn new(texture: &'a wgpu::Texture, camera: (Mat4, [f32; 3])) -> Self {
        Self {
            texture,
            camera,
            shading: SceneShading::Lit,
            selected: None,
            hidden: None,
            preview_particles: None,
        }
    }
}

impl Renderer {
    /// 按当前画质和视图查询已驻留的模型。游戏视图传 None，沿用运行时的相机选择。
    /// 属性面板不应为查看金属度而重新解码模型，或改变流式加载的淘汰顺序。
    pub fn resident_view_model(
        &self,
        world: &World,
        entity: EntityId,
        editor_eye: Option<[f32; 3]>,
    ) -> Option<&crate::Mesh> {
        let key = world.key(entity)?;
        let model = if world.get::<xgc_world::LodGroup>(key).is_some() {
            // 只取机位，投影宽高比不影响 LOD。
            let eye = editor_eye.unwrap_or_else(|| game_view_projection(world, 1, 1).1);
            crate::explain_draw_model(world, key, eye, self.lod_bias).ok()?
        } else {
            world.primary_model(key)?
        };
        self.meshes.resident(model)
    }

    /// 渲染场景和 HUD。无活动相机时在裁剪空间绘制。
    pub fn render(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
    ) -> Result<RenderStats, GpuError> {
        let stats = self.render_selected(context, target, world, None)?;
        self.finish_hud(context, target, world, &GameText::default(), stats)
    }

    /// 播放器和编辑器 Play 共用游戏机位。缺活动相机时使用固定的俯瞰机位。
    pub fn render_game(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        text: &GameText,
    ) -> Result<RenderStats, GpuError> {
        self.game_frame(context, target, world, text, None)
            .map(|(game, _)| game)
    }

    /// 编辑器预览与播放器走同一个游戏帧。即使绘制失败也要换回观察机位的附件。
    pub fn render_preview(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        text: &GameText,
        targets: &mut super::ViewTargets,
        scene: Option<SceneView<'_>>,
    ) -> Result<(RenderStats, Option<RenderStats>), GpuError> {
        std::mem::swap(&mut self.targets, targets);
        let result = self.game_frame(
            context,
            target,
            world,
            text,
            scene.map(|s| (s, &mut *targets)),
        );
        std::mem::swap(&mut self.targets, targets);
        result
    }

    fn game_frame(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        text: &GameText,
        scene: Option<(SceneView<'_>, &mut super::ViewTargets)>,
    ) -> Result<(RenderStats, Option<RenderStats>), GpuError> {
        let camera = game_view_projection(world, target.width(), target.height());
        self.ensure_frame_targets(context, target)?;
        self.begin_model_frame(context, world, camera.1);
        // 以游戏相机决定预取，第二台相机继续使用本帧已固定的模型，最后统一回收。
        let result = self
            .render_camera(
                context,
                world,
                SceneView::new(target, camera),
                CameraSource::Game,
            )
            .and_then(|game| {
                let stats = if let Some((scene, targets)) = scene {
                    std::mem::swap(&mut self.targets, targets);
                    let result = self
                        .ensure_frame_targets(context, scene.texture)
                        .and_then(|()| {
                            self.render_camera(context, world, scene, CameraSource::Scene)
                        });
                    std::mem::swap(&mut self.targets, targets);
                    Some(result?)
                } else {
                    None
                };
                Ok((game, stats))
            });
        self.particles.clear();
        self.end_model_frame(context, world, camera.1);
        let (game, scene) = result?;
        Ok((self.finish_hud(context, target, world, text, game)?, scene))
    }

    /// 截图沿用场景相机或顺光自动取景，并按场景包围球计算裁剪面。
    pub fn render_shot(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        text: &GameText,
    ) -> Result<RenderStats, GpuError> {
        let (width, height) = (target.width(), target.height());
        let frame = crate::shot::shot_frame(world, &mut self.meshes, width, height)
            .map_err(|err| GpuError::Mesh(err.to_string()))?;
        let camera = (frame.view_projection(width, height), frame.camera.eye);
        let stats = self.render_view(context, world, SceneView::new(target, camera))?;
        self.finish_hud(context, target, world, text, stats)
    }

    /// 编辑视口用强调色绘制选中的实体。
    pub fn render_selected(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        selected: Option<EntityId>,
    ) -> Result<RenderStats, GpuError> {
        let camera = camera_view_projection_with_eye(world, target.width(), target.height())
            .unwrap_or((IDENTITY, [0.0; 3]));
        self.render_view(
            context,
            world,
            SceneView {
                selected,
                ..SceneView::new(target, camera)
            },
        )
    }

    /// 指定临时观察机位，供编辑器导航使用，不改世界中的游戏相机。
    pub fn render_view(
        &mut self,
        context: &GpuContext,
        world: &World,
        scene: SceneView<'_>,
    ) -> Result<RenderStats, GpuError> {
        let target = scene.texture;
        let eye = scene.camera.1;
        // 先把帧目标和贴图绑定准备好：预取 worker 需要 `textures` 才能在后台建贴图绑定组。
        self.ensure_frame_targets(context, target)?;
        self.begin_model_frame(context, world, eye);
        let result = self.render_camera(context, world, scene, CameraSource::Scene);
        self.particles.clear();
        self.end_model_frame(context, world, eye);
        result
    }

    fn render_camera(
        &mut self,
        context: &GpuContext,
        world: &World,
        mut view: SceneView<'_>,
        source: CameraSource,
    ) -> Result<RenderStats, GpuError> {
        let target = view.texture;
        let (view_proj, eye) = view.camera;
        if let Some(preview) = view.preview_particles {
            preview.clone_into(&mut self.particles);
        }
        if let Some(hidden) = view.hidden.filter(|set| !set.is_empty()) {
            self.particles.retain(|p| !hidden.contains(&p.emitter));
        }
        let diagnostic = view.shading != SceneShading::Lit;
        if diagnostic {
            // 诊断值不能混入选择染色、粒子、历史光照或后处理。这里只重置当前视图的历史。
            view.selected = None;
            self.particles.clear();
            self.reset_taa_history();
        }
        let width = target.width();
        let height = target.height();
        self.with_prepared_list(context, world, &view, |renderer, list| {
            renderer
                .ensure_project_surfaces(context)
                .map_err(GpuError::Pipeline)?;
            renderer.markers.mark("list");
            let mut lighting = renderer.frame_lighting(world, eye);
            lighting.shading = view.shading;
            let scene_view_proj = if diagnostic {
                view_proj
            } else {
                renderer.taa_begin(context, width, height, view_proj, world.origin())
            };
            let scene = renderer.hdr_scene_texture(context, width, height);
            let mut stats = renderer.render_list(
                context,
                &scene,
                world,
                &list,
                CameraMatrices {
                    scene: scene_view_proj,
                    shadow: view_proj,
                },
                lighting,
            )?;
            let shaded = if diagnostic {
                scene
            } else {
                let resolved = renderer.taa_resolve(
                    context,
                    &scene,
                    &list,
                    (view_proj, scene_view_proj),
                    eye,
                    &mut stats,
                );
                renderer.ssao_apply(context, &resolved, view_proj, eye, &mut stats)
            };
            renderer.present_scene(context, target, &shaded, &mut stats, view.shading);
            renderer.visibility.record(source, &list, stats, eye);
            if let Ok(mut list) = std::sync::Arc::try_unwrap(list) {
                renderer.animated_poses.recycle(&mut list);
            }
            Ok(stats)
        })
    }

    fn finish_hud(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        text: &GameText,
        mut stats: RenderStats,
    ) -> Result<RenderStats, GpuError> {
        self.render_ui(context, target, world, text)?;
        stats.ui_draws = self.ui_batch.as_ref().map_or(0, |batch| batch.draws);
        stats.passes += usize::from(stats.ui_draws > 0);
        Ok(stats)
    }
}
