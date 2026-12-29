//! 运行视口、编辑视口和截图共用场景、后处理与 HUD 阶段。

use xgc_asset::localization::GameText;
use xgc_base::EntityId;
use xgc_world::World;

use crate::camera::{camera_view_projection_with_eye, game_view_projection, Mat4, IDENTITY};
use crate::gpu::{GpuContext, GpuError};

use super::{CameraMatrices, RenderStats, Renderer};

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
        let camera = game_view_projection(world, target.width(), target.height());
        let stats = self.render_view(context, target, world, camera, None)?;
        self.finish_hud(context, target, world, text, stats)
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
        let stats = self.render_view(context, target, world, camera, None)?;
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
        self.render_view(context, target, world, camera, selected)
    }

    /// 指定临时观察机位，供编辑器导航使用，不改世界中的游戏相机。
    pub fn render_view(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        (view_proj, eye): (Mat4, [f32; 3]),
        selected: Option<EntityId>,
    ) -> Result<RenderStats, GpuError> {
        let width = target.width();
        let height = target.height();
        // 先把帧目标和贴图绑定准备好：预取 worker 需要 `textures` 才能在后台建贴图绑定组。
        self.ensure_frame_targets(context, target)?;
        self.begin_model_frame(context, world, eye);
        let result = self.with_prepared_list(
            context,
            target,
            world,
            (view_proj, eye),
            selected,
            |renderer, list| {
                let lighting = renderer.frame_lighting(world, eye);
                let scene_view_proj = renderer.taa_begin(context, width, height, view_proj);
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
                let resolved = renderer.taa_resolve(context, &scene, view_proj, eye, &mut stats);
                let shaded = renderer.ssao_apply(context, &resolved, view_proj, eye, &mut stats);
                renderer.present_scene(context, target, &shaded, &mut stats);
                if let Ok(mut list) = std::sync::Arc::try_unwrap(list) {
                    renderer.animated_poses.recycle(&mut list);
                }
                Ok(stats)
            },
        );
        // 无论本帧成功与否都要收尾：清驻留标记 / 按预算淘汰 / 同步 GPU 淘汰 / 发起下一次预取。
        self.end_model_frame(context, world, eye);
        result
    }

    fn finish_hud(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        text: &GameText,
        mut stats: RenderStats,
    ) -> Result<RenderStats, GpuError> {
        stats.ui_draws = self.render_ui(context, target, world, text)?;
        stats.passes += usize::from(stats.ui_draws > 0);
        Ok(stats)
    }
}
