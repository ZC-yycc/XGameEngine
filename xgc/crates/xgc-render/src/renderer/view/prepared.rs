//! 已完成模拟的世界可先提交场景，再等待交换链。借用渲染器直至该帧完成或被丢弃。
use super::{CameraInput, CameraSource, GpuContext, GpuError, RenderStats, Renderer, SceneView};
use crate::camera::game_view_projection;
use crate::draw::DrawList;
use crate::ViewTargets;
use std::sync::Arc;
use xgc_asset::localization::GameText;
use xgc_world::World;

pub(super) struct ShadedCamera {
    pub(super) stats: RenderStats,
    pub(super) color: Arc<wgpu::Texture>,
    pub(super) list: Arc<DrawList>,
}

impl ShadedCamera {
    pub(super) fn present(
        self,
        renderer: &mut Renderer,
        context: &GpuContext,
        target: &wgpu::Texture,
        view: &CameraInput<'_>,
        source: CameraSource,
    ) -> RenderStats {
        let mut stats = self.stats;
        renderer.present_scene(context, target, &self.color, &mut stats, view.shading);
        renderer
            .visibility
            .record(source, &self.list, stats, view.camera.1);
        if let Ok(mut list) = Arc::try_unwrap(self.list) {
            renderer.animated_poses.recycle(&mut list);
        }
        stats
    }
}

/// 已提交到场景附件的游戏帧。只能交给同尺寸、同格式的输出一次。
/// 获取窗口图像失败时直接丢弃，释放驻留引用并使未显示的时域历史失效。
#[must_use = "取到输出后调用 render_to，窗口失效时丢弃本帧"]
pub struct PreparedGameFrame<'a> {
    renderer: &'a mut Renderer,
    context: &'a GpuContext,
    world: &'a World,
    text: &'a GameText,
    view: CameraInput<'a>,
    shaded: Option<ShadedCamera>,
}

impl Renderer {
    /// 对已推进模拟的世界，先提交阴影、场景和时域处理。获取窗口图像后再完成显示转换与游戏 UI。
    /// 若调用者必须在成功取图后才推进模拟，可直接对已有输出调用 render_game。
    pub fn prepare_game_frame<'a>(
        &'a mut self,
        context: &'a GpuContext,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        world: &'a World,
        text: &'a GameText,
    ) -> Result<PreparedGameFrame<'a>, GpuError> {
        if size.contains(&0) {
            return Err(GpuError::UnsupportedUsage("游戏帧尺寸不能为空".into()));
        }
        self.ensure_frame_targets(context, size)?;
        let camera = game_view_projection(world, size[0], size[1]);
        self.begin_model_frame(context, world, camera.1);
        let mut view = CameraInput {
            size,
            format,
            camera,
            shading: super::SceneShading::Lit,
            selected: None,
            hidden: None,
            preview_particles: None,
        };
        let shaded = match self.shade_camera(context, world, &mut view) {
            Ok(shaded) => shaded,
            Err(err) => {
                self.reset_taa_history();
                self.particles.clear();
                self.end_model_frame(context, world, camera.1);
                return Err(err);
            }
        };
        Ok(PreparedGameFrame {
            renderer: self,
            context,
            world,
            text,
            view,
            shaded: Some(shaded),
        })
    }
}

impl PreparedGameFrame<'_> {
    /// 只在输出阶段访问窗口纹理，不改变窗口呈现方式、采样数或队列深度。
    pub fn render_to(self, target: &wgpu::Texture) -> Result<RenderStats, GpuError> {
        self.finish(target, None).map(|(game, _)| game)
    }

    pub(super) fn finish(
        mut self,
        target: &wgpu::Texture,
        scene: Option<(SceneView<'_>, &mut ViewTargets)>,
    ) -> Result<(RenderStats, Option<RenderStats>), GpuError> {
        if [target.width(), target.height()] != self.view.size
            || target.format() != self.view.format
            || target.sample_count() != 1
            || !target
                .usage()
                .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
        {
            return Err(GpuError::UnsupportedUsage(
                "输出与已准备的游戏帧不符".into(),
            ));
        }
        let renderer = &mut *self.renderer;
        let context = self.context;
        let game = self.shaded.take().unwrap().present(
            renderer,
            context,
            target,
            &self.view,
            CameraSource::Game,
        );
        let result = scene
            .map(|(scene, targets)| {
                std::mem::swap(&mut renderer.targets, targets);
                let result = renderer
                    .ensure_frame_targets(context, [scene.texture.width(), scene.texture.height()])
                    .and_then(|()| {
                        renderer.render_camera(context, self.world, scene, CameraSource::Scene)
                    });
                std::mem::swap(&mut renderer.targets, targets);
                result
            })
            .transpose();
        renderer.particles.clear();
        renderer.end_model_frame(context, self.world, self.view.camera.1);
        let scene = result?;
        Ok((
            renderer.finish_hud(context, target, self.world, self.text, game)?,
            scene,
        ))
    }
}

impl Drop for PreparedGameFrame<'_> {
    fn drop(&mut self) {
        if self.shaded.is_some() {
            self.renderer.reset_taa_history();
            self.renderer.particles.clear();
            self.renderer
                .end_model_frame(self.context, self.world, self.view.camera.1);
        }
    }
}
