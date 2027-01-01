//! UI13 实窗回归。仅打开已准备的 XGame 副本，使用生产工作区和两份独立视口纹理。
#[path = "ui_workspace/screen.rs"]
mod screen;
use screen::{Screen, PHASES};
use std::{fs, path::PathBuf};
use xgc_editor::native::{
    self,
    fonts::{install, Sources},
};
use xgc_ui::{
    draw::Painter,
    native::{Application, Event, Frame, PhysicalSize, Window, WindowEvent, Windows},
    text::Fonts,
    visual::ControlPainter,
};

struct App<'a> {
    size: [u32; 2],
    scale: f64,
    case: PathBuf,
    fonts: &'a Fonts,
    step: usize,
    controls: ControlPainter<'a>,
    display: Option<(Painter, Screen)>,
}

impl Application for App<'_> {
    type Message = ();
    fn event(&mut self, windows: &mut Windows<'_, ()>, event: Event<()>) -> Result<(), String> {
        match event {
            Event::Started => {
                let key = windows.open(
                    Window::default_attributes()
                        .with_active(false)
                        .with_resizable(false)
                        .with_title("XGC Workspace")
                        .with_inner_size(PhysicalSize::new(self.size[0], self.size[1])),
                )?;
                let gpu = native::scene_gpu(windows.graphics().unwrap());
                assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
                println!(
                    "adapter={} backend={:?} size={:?} scale={}",
                    gpu.adapter_info().name,
                    gpu.adapter_info().backend,
                    self.size,
                    self.scale
                );
                let painter = Painter::new(gpu.device());
                let t = windows.tree(key).unwrap();
                let mut screen = Screen::new(
                    t, gpu, &self.case, &painter, self.fonts, self.size, self.scale,
                )?;
                screen.sync(t, self.fonts)?;
                self.display = Some((painter, screen));
                let sender = windows.sender();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(180));
                    let _ = sender.send(());
                });
            }
            Event::Message(()) => return Err("Workspace window timed out.".into()),
            Event::Window(_, WindowEvent::CloseRequested | WindowEvent::Destroyed)
                if self.step < PHASES.len() =>
            {
                return Err("Interrupted.".into())
            }
            Event::Presented(key) => {
                self.step += 1;
                if self.step == PHASES.len() {
                    windows.close(key);
                } else {
                    windows.redraw(key);
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn draw(&mut self, mut frame: Frame<'_>) -> Result<(), String> {
        assert_eq!([frame.info.size.width, frame.info.size.height], self.size);
        let (painter, s) = self.display.as_mut().unwrap();
        let phase = PHASES[self.step];
        s.advance(frame.tree, self.fonts, phase)?;
        let (scene, game) = s.render(frame.tree, painter)?;
        let gpu = &s.gpu;
        let mut list =
            self.controls
                .draw(frame.tree, painter, gpu.device(), gpu.queue(), |id| {
                    s.look(id)
                })?;
        s.dock.paint_hint(frame.tree, &mut list);
        let (bytes, _) = native::capture(gpu, painter, &list)?;
        fs::write(self.case.join(format!("{phase}.rgba")), &bytes).map_err(|e| e.to_string())?;
        println!(
            "phase={phase} scene={scene:?} game={game:?} popup={:?}",
            frame
                .tree
                .popup()
                .and_then(|id| frame.tree.geometry(id))
                .map(|v| v.visible)
        );
        if phase == "menu" {
            let rect = frame
                .tree
                .geometry(frame.tree.popup().unwrap())
                .unwrap()
                .visible;
            let i = ((rect.max[1] - 5) * self.size[0] + rect.max[0] - 4) as usize * 4;
            let panel = frame.tree.view_metrics().unwrap().2.colors.panel.0;
            assert_eq!(
                &bytes[i..i + 4],
                &panel,
                "Window menu must cover the viewport"
            );
        }
        s.check_fields(frame.tree);
        frame.paint(painter, &list)?;
        Ok(())
    }
}

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let case = PathBuf::from(args.next().ok_or("Use a new folder with an XGame copy.")?)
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
    let original = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../projects/XGame")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if copy == original
        || copy.parent() != Some(case.as_path())
        || case.join("layout.rgba").exists()
    {
        return Err("Use a fresh project copy.".into());
    }
    let fonts = install(Sources::Bundled)?;
    let mut app = App {
        size,
        scale,
        case,
        fonts: &fonts,
        step: 0,
        controls: ControlPainter::new(&fonts),
        display: None,
    };
    native::run(&mut app)?;
    assert_eq!(app.step, PHASES.len());
    assert_eq!(fonts.system_queries(), 0);
    Ok(())
}
