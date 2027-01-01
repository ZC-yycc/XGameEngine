//! 窗口与无头取证使用相同的游戏视口、画质和 HUD 渲染入口。

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use xgc_host::ScriptedRunner;
use xgc_render::{GpuContext, RenderQuality, RenderSettings, Renderer};
use xgc_sim::DEFAULT_UI_VIEWPORT;

pub(crate) struct SceneView {
    pub(crate) texture: wgpu::Texture,
    pub(crate) context: GpuContext,
    renderer: Renderer,
}

impl SceneView {
    pub(crate) fn new(
        context: GpuContext,
        mut renderer: Renderer,
        (render, quality): (RenderSettings, RenderQuality),
    ) -> Self {
        let [width, height] = DEFAULT_UI_VIEWPORT;
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let texture = context.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("xgc-player-viewport"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: usage | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        renderer.apply_project_settings(&context, render, quality);
        Self {
            texture,
            context,
            renderer,
        }
    }

    #[cfg(test)]
    pub(crate) fn apply_settings(&mut self, (render, quality): (RenderSettings, RenderQuality)) {
        self.renderer
            .apply_project_settings(&self.context, render, quality);
        self.reset_history();
    }

    pub(crate) fn reset_history(&mut self) {
        self.renderer.reset_taa_history();
    }

    pub(crate) fn render(&mut self, runner: &ScriptedRunner) -> Result<(), String> {
        render_to(&mut self.renderer, &self.context, &self.texture, runner).map(|_| ())
    }
}

/// 实窗直接传入交换链，只有无头截图使用离屏纹理。
pub(crate) fn render_to(
    renderer: &mut Renderer,
    context: &GpuContext,
    target: &wgpu::Texture,
    runner: &ScriptedRunner,
) -> Result<xgc_render::RenderStats, String> {
    renderer.plan_project_materials(runner.cell_materials())?;
    renderer.set_particles(runner.particle_quads().to_vec());
    let rendered = renderer
        .render_game(context, target, runner.world(), runner.game_text())
        .map_err(|err| format!("渲染失败：{err}"))?;
    // 本帧可能刚提交分区，先消费上次预测，再撤下或更新预取。
    renderer.prefetch_project_maps(runner.upcoming_cell_materials());
    Ok(rendered)
}

pub(crate) fn write_png(
    context: &GpuContext,
    target: &wgpu::Texture,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let (width, height) = (target.width(), target.height());
    let pixels = context.read_texture_rgba8(target, width, height)?;
    let file = File::create_new(path)?;
    let mut out = BufWriter::new(file);
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&pixels)?;
    writer.finish()?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod hud_bench;

#[cfg(test)]
mod town;

#[cfg(test)]
mod tests {
    use super::*;
    use xgc_asset::AssetPaths;
    use xgc_world::{
        Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, Transform, World,
    };

    #[test]
    fn player_view_frames_scenes_without_an_active_camera() {
        let Ok(gpu) = GpuContext::headless() else {
            eprintln!("skip: 没有可用 GPU 适配器");
            return;
        };
        let assets = AssetPaths::new(".", Default::default(), None);
        let world_with_plane = || {
            let mut world = World::new();
            world.set_environment(SceneEnvironment {
                lights: Vec::new(),
                ambient: [1.0; 3],
            });
            // 单位矩阵会把整个平面裁掉，固定俯瞰机位则看得到。
            let pose = Transform {
                position: [0.0, 0.0, -1.0],
                ..Transform::default()
            };
            world.spawn((
                pose,
                GlobalTransform::from_local(&pose),
                MeshRenderer {
                    model: "builtin://quad".into(),
                },
                Material {
                    base_color: [1.0, 0.0, 0.0, 1.0],
                    ..Material::default()
                },
            ));
            world
        };
        let mut explicit = world_with_plane();
        let pose = Transform {
            position: [0.0, 0.0, -2.0],
            ..Transform::default()
        };
        explicit.spawn((pose, GlobalTransform::from_local(&pose), Camera::default()));
        let (runner, meshes) = ScriptedRunner::with_assets(world_with_plane(), assets.clone());
        let mut view = SceneView::new(
            gpu,
            Renderer::for_game(meshes, runner.world(), Default::default()),
            Default::default(),
        );

        let (empty, _) = ScriptedRunner::with_assets(World::new(), assets.clone());
        let (explicit, _) = ScriptedRunner::with_assets(explicit, assets);
        let mut pixels = |runner: &ScriptedRunner| {
            view.render(runner).unwrap();
            let [width, height] = DEFAULT_UI_VIEWPORT;
            view.context
                .read_texture_rgba8(&view.texture, width, height)
                .unwrap()
        };
        let empty = pixels(&empty);
        let original = pixels(&runner);
        let covered = original
            .chunks_exact(4)
            .zip(empty.chunks_exact(4))
            .filter(|(plane, background)| plane != background)
            .count();
        assert!(
            covered > 100,
            "缺省游戏机位应拍到原点附近的平面，像素数为 {covered}"
        );
        assert!(pixels(&explicit) == empty, "显式相机的朝向应当优先");
        // 在同一设备和世界上改档再还原，直接比较视口原文，避免只断言配置对象。
        if view.context.scene_sample_count() >= 4 {
            let mut preferences = xgc_host::Preferences::default();
            let mut render = |preset| {
                preferences.quality = preset;
                view.apply_settings((
                    Default::default(),
                    preferences.render_quality(Default::default()),
                ));
                view.render(&runner).unwrap();
                let [w, h] = DEFAULT_UI_VIEWPORT;
                view.context
                    .read_texture_rgba8(&view.texture, w, h)
                    .unwrap()
            };
            let low = render(Some(xgc_render::QualityPreset::Low));
            let changed = low
                .chunks_exact(4)
                .zip(original.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert!(changed > 0, "低画质没有改变实际边缘采样");
            assert!(render(None) == original, "还原默认画质后视口有残留");
            eprintln!("画质切换改变 {changed} 像素，恢复后逐字节相同");
        }
    }
}
