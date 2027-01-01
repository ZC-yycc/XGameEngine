//! UI12 只由 verify_edit.ps1 在独立项目副本上运行。每次提交和呈现后才推进到下一步。
#[path = "ui_edit/flow.rs"]
mod flow;
#[path = "ui_edit/screen.rs"]
mod screen;
use flow::{Trace, PHASES};
use screen::Screen;
use std::{fs, path::PathBuf};
use xgc_asset::localization::GameText;
use xgc_editor::{
    hud_ops,
    native::{
        self,
        fonts::{install, Sources},
        Viewport,
    },
};
use xgc_render::{GpuContext, Renderer, ViewTargets};
use xgc_ui::{
    draw::Painter,
    layout::Pixels,
    native::{Application, Event, Frame, PhysicalSize, Window, WindowEvent, Windows},
    text::Fonts,
    visual::ControlPainter,
};

struct Display<'a> {
    gpu: GpuContext,
    painter: Painter,
    controls: ControlPainter<'a>,
    renderer: Renderer,
    text: GameText,
    scene: Viewport,
    game: Viewport,
    targets: ViewTargets,
    region: Pixels,
    snapshot: Option<wgpu::Texture>,
}
impl Display<'_> {
    fn draw(&mut self, s: &mut Screen, mut frame: Frame<'_>) -> Result<(), String> {
        let gpu = &self.gpu;
        let region = frame.tree.geometry(s.viewport).unwrap().visible;
        assert_eq!(region, self.region);
        let panel = s.panel.as_ref().unwrap();
        let (game, edit) = s
            .state
            .with_scene_view(|state, view| {
                let camera = view.scene_frame(state, &mut self.renderer, self.scene.target())?;
                self.renderer.render_preview(
                    gpu,
                    self.game.texture(),
                    panel.view_world(state),
                    &self.text,
                    &mut self.targets,
                    Some(camera),
                )
            })
            .ok_or("Missing camera.")?
            .map_err(|e| e.to_string())?;
        assert!(game.draws > 0 && edit.unwrap().draws > 0);
        let mut list =
            self.controls
                .draw(frame.tree, &self.painter, gpu.device(), gpu.queue(), |id| {
                    s.look(id)
                })?;
        list.clipped(region, |out| out.viewport(region, self.scene.image()));
        frame.paint(&mut self.painter, &list)?;
        if !frame.target.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            return Err("This window does not support surface capture.".into());
        }
        let copy = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("edit-result"),
            size: frame.target.size(),
            dimension: wgpu::TextureDimension::D2,
            format: frame.target.format(),
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        });
        frame.encoder.copy_texture_to_texture(
            frame.target.as_image_copy(),
            copy.as_image_copy(),
            frame.target.size(),
        );
        self.snapshot = Some(copy);
        Ok(())
    }
    fn read(&mut self, case: &std::path::Path, phase: &str) -> Result<Vec<u8>, String> {
        let frame = self.snapshot.take().ok_or("Frame was not encoded.")?;
        let w = frame.width();
        let rgba = self
            .gpu
            .read_texture_rgba8(&frame, w, frame.height())
            .map_err(|e| e.to_string())?;
        fs::write(case.join(format!("{phase}.rgba")), &rgba).map_err(|e| e.to_string())?;
        let [x, y] = self.region.min;
        let [width, height] = self.region.size();
        let mut pixels = Vec::new();
        for row in y..y + height {
            let start = ((row * w + x) * 4) as usize;
            pixels.extend_from_slice(&rgba[start..start + 4 * width as usize]);
        }
        let texture = self
            .gpu
            .read_texture_rgba8(self.scene.texture(), width, height)
            .map_err(|e| e.to_string())?;
        assert_eq!(pixels.len(), texture.len());
        assert!(
            pixels
                .chunks_exact(4)
                .zip(texture.chunks_exact(4))
                .all(|(a, b)| a[..3] == b[..3]),
            "Viewport and surface differ"
        );
        Ok(pixels)
    }
}

struct App<'a> {
    size: [u32; 2],
    scale: f64,
    case: PathBuf,
    fonts: &'a Fonts,
    stage: usize,
    content: Option<(Screen, Trace, Display<'a>)>,
}

impl Application for App<'_> {
    type Message = ();
    fn event(&mut self, w: &mut Windows<'_, ()>, event: Event<()>) -> Result<(), String> {
        match event {
            Event::Started => {
                let key = w.open(
                    Window::default_attributes()
                        .with_active(false)
                        .with_resizable(false)
                        .with_title("XGC Scene Edit")
                        .with_inner_size(PhysicalSize::new(self.size[0], self.size[1])),
                )?;
                let gpu = native::scene_gpu(w.graphics().unwrap());
                assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
                let t = w.tree(key).unwrap();
                let mut s = Screen::build(t, &self.case, self.size, self.scale)?;
                s.sync(t, self.fonts)?;
                let trace = Trace::new(&s, &self.case);
                let painter = Painter::new(gpu.device());
                let region = t.geometry(s.viewport).unwrap().visible;
                let scene = Viewport::new(&gpu, &painter, region.size())?;
                let game = Viewport::new(&gpu, &painter, [320, 180])?;
                println!(
                    "adapter={} backend={:?} size={:?} scale={} region={:?} extent={:?}",
                    gpu.adapter_info().name,
                    gpu.adapter_info().backend,
                    self.size,
                    self.scale,
                    region.min,
                    region.size()
                );
                let display = Display {
                    renderer: native::viewport_renderer(&s.state, &gpu),
                    text: hud_ops::load_text(&s.state, xgc_host::Language::English)?,
                    controls: ControlPainter::new(self.fonts),
                    gpu,
                    painter,
                    region,
                    scene,
                    game,
                    targets: Default::default(),
                    snapshot: None,
                };
                self.content = Some((s, trace, display));
                let sender = w.sender();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(150));
                    let _ = sender.send(());
                });
            }
            Event::Message(()) => return Err("Window timed out.".into()),
            Event::Window(_, WindowEvent::CloseRequested | WindowEvent::Destroyed)
                if self.stage != PHASES.len() =>
            {
                return Err("Interrupted.".into())
            }
            Event::Presented(key) => {
                let (s, trace, display) = self.content.as_mut().unwrap();
                let phase = PHASES[self.stage];
                let scene = display.read(&self.case, phase)?;
                trace.check(s, w.tree(key).unwrap(), &self.case, phase, scene);
                self.stage += 1;
                if self.stage == PHASES.len() {
                    w.close(key);
                } else {
                    w.redraw(key);
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn draw(&mut self, frame: Frame<'_>) -> Result<(), String> {
        assert_eq!([frame.info.size.width, frame.info.size.height], self.size);
        let (s, _, display) = self.content.as_mut().unwrap();
        flow::input(frame.tree, s, PHASES[self.stage]);
        s.sync(frame.tree, self.fonts)?;
        if PHASES[self.stage] == "reopen" {
            // 重新加载工程后清空视口和渲染历史，避免复用上次的纹理冒充新画面。
            display.renderer = native::viewport_renderer(&s.state, &display.gpu);
            display.text = hud_ops::load_text(&s.state, xgc_host::Language::English)?;
            display.targets = Default::default();
            display.scene = Viewport::new(&display.gpu, &display.painter, display.region.size())?;
            display.game = Viewport::new(&display.gpu, &display.painter, [320, 180])?;
        }
        display.draw(s, frame)
    }
}
fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let case = PathBuf::from(
        args.next()
            .ok_or("Run verify_edit.ps1 with a new output folder.")?,
    )
    .canonicalize()
    .map_err(|e| e.to_string())?;
    let (size, scale) = match args.next().and_then(|s| s.into_string().ok()).as_deref() {
        Some("1280") => ([1280, 720], 1.),
        Some("1440") => ([1440, 900], 1.25),
        Some("1920") => ([1920, 1080], 1.5),
        _ => return Err("Choose a verification size.".into()),
    };
    let copy = case
        .join("XGame")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../projects/XGame")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if copy == source
        || copy.parent() != Some(case.as_path())
        || !case.join("inputs.txt").is_file()
        || case.join("select.rgba").exists()
    {
        return Err("Use a fresh project copy created by verify_edit.ps1.".into());
    }
    let fonts = install(Sources::Bundled)?;
    let mut app = App {
        size,
        scale,
        case,
        fonts: &fonts,
        stage: 0,
        content: None,
    };
    native::run(&mut app)?;
    assert_eq!(app.stage, PHASES.len());
    assert_eq!(fonts.system_queries(), 0);
    Ok(())
}
