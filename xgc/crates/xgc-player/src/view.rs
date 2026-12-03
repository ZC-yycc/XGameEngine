//! 窗口与无头取证使用相同的游戏视口、画质和 HUD 渲染入口。

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use eframe::wgpu;
use xgc_host::ScriptedRunner;
use xgc_render::{GpuContext, MeshCache, RenderQuality, RenderSettings, Renderer};
use xgc_sim::DEFAULT_UI_VIEWPORT;

pub(crate) struct SceneView {
    pub(crate) texture: wgpu::Texture,
    pub(crate) context: GpuContext,
    renderer: Renderer,
}

impl SceneView {
    pub(crate) fn new(
        context: GpuContext,
        meshes: MeshCache,
        (render, quality): (RenderSettings, RenderQuality),
        capture: bool,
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
            usage: if capture {
                usage | wgpu::TextureUsages::COPY_SRC
            } else {
                usage
            },
            view_formats: &[],
        });
        let mut renderer = Renderer::new(meshes);
        renderer.apply_project_settings(&context, render, quality);
        Self {
            texture,
            context,
            renderer,
        }
    }

    pub(crate) fn reset_history(&mut self) {
        self.renderer.reset_taa_history();
    }

    pub(crate) fn render(&mut self, runner: &ScriptedRunner) -> Result<(), String> {
        self.renderer
            .set_particles(runner.particle_quads().to_vec());
        self.renderer
            .render(&self.context, &self.texture, runner.world())
            .map(|_| ())
            .map_err(|err| format!("渲染失败：{err}"))
    }

    pub(crate) fn capture(&self, path: &Path) -> Result<(), String> {
        self.write_png(path)
            .map_err(|err| format!("保存游戏视口 {} 失败：{err}", path.display()))
    }

    fn write_png(&self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let [width, height] = DEFAULT_UI_VIEWPORT;
        let pixels = self
            .context
            .read_texture_rgba8(&self.texture, width, height)?;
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
}
