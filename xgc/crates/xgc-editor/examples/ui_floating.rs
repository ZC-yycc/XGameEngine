//! UI14 实窗回归。由同进程的两棵原生控件树接收系统鼠标消息。
#[path = "ui_floating/screen.rs"]
mod screen;

use screen::Screen;
use std::{fs, path::PathBuf};
use xgc_editor::{
    native::{
        self,
        fonts::{install, Sources},
    },
    workspace::LayoutFile,
};
use xgc_render::GpuContext;
use xgc_ui::{
    draw::Painter,
    native::{
        Application, Event, Frame, PhysicalPosition, PhysicalSize, Window, WindowEvent, Windows,
    },
    text::Fonts,
    visual::ControlPainter,
};

pub enum Signal {
    Timeout,
    Queue(u32, std::sync::mpsc::Receiver<()>),
}

struct App<'a> {
    size: [u32; 2],
    out: PathBuf,
    boot: bool,
    fonts: &'a Fonts,
    controls: ControlPainter<'a>,
    view: Option<(GpuContext, Painter, Screen)>,
}
impl Application for App<'_> {
    type Message = Signal;
    fn event(
        &mut self,
        windows: &mut Windows<'_, Signal>,
        event: Event<Signal>,
    ) -> Result<(), String> {
        match event {
            Event::Started => {
                let key = windows.open(
                    Window::default_attributes()
                        .with_title("XGC Floating Test")
                        .with_active(false)
                        .with_decorations(false)
                        .with_position(PhysicalPosition::new(0, 0))
                        .with_inner_size(PhysicalSize::<u32>::from(self.size)),
                )?;
                let gpu = native::scene_gpu(windows.graphics().unwrap());
                assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
                println!(
                    "adapter={} backend={:?}",
                    gpu.adapter_info().name,
                    gpu.adapter_info().backend
                );
                let file = LayoutFile::local()?;
                if file.path() != self.out.join("XGC/Editor/layout.json") {
                    return Err("Use an isolated preferences folder.".into());
                }
                let mut s = Screen::start(windows, key, file, self.boot)?;
                s.sync(windows, self.fonts)?;
                let painter = Painter::new(gpu.device());
                self.view = Some((gpu, painter, s));
                let sender = windows.sender();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(90));
                    let _ = sender.send(Signal::Timeout);
                });
                // 只暂停验收程序的分派，等驱动把整组原生消息排入队列。
                let sender = windows.sender();
                std::thread::spawn(move || {
                    use std::io::BufRead;
                    let mut input = std::io::stdin().lock().lines();
                    for n in 1.. {
                        if !matches!(input.next(), Some(Ok(s)) if s == "begin") {
                            break;
                        }
                        let (done, resume) = std::sync::mpsc::channel();
                        if sender.send(Signal::Queue(n, resume)).is_err()
                            || !matches!(input.next(), Some(Ok(s)) if s == "end")
                            || done.send(()).is_err()
                        {
                            break;
                        }
                    }
                });
            }
            Event::Input(key) => {
                let tree = windows.tree(key).unwrap();
                println!(
                    "input={key:?} hovered={:?} captured={:?} focus={:?} busy={}",
                    tree.hovered(),
                    tree.captured(),
                    tree.focused(),
                    tree.keyboard().pointer_busy
                );
                self.view
                    .as_mut()
                    .unwrap()
                    .2
                    .input(windows, key, self.fonts)?;
            }
            Event::Window(key, event) => {
                let s = &mut self.view.as_mut().unwrap().2;
                if let Some(id) = s.desktop.id(key) {
                    match event {
                        WindowEvent::CursorLeft { .. }
                        | WindowEvent::CursorEntered { .. }
                        | WindowEvent::CursorMoved { .. }
                        | WindowEvent::MouseInput { .. }
                        | WindowEvent::Focused(_) => println!("window={id:?} {event:?}"),
                        WindowEvent::CloseRequested => s.close(windows, id, self.fonts)?,
                        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                            s.sync(windows, self.fonts)?
                        }
                        _ => {}
                    }
                }
            }
            Event::Message(Signal::Timeout) => return Err("Floating test timed out.".into()),
            Event::Message(Signal::Queue(n, resume)) => {
                println!("queue={n}");
                resume
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .map_err(|_| "Input queue timed out.")?;
            }
            _ => {}
        }
        Ok(())
    }
    fn draw(&mut self, mut frame: Frame<'_>) -> Result<(), String> {
        let (gpu, painter, s) = self.view.as_mut().unwrap();
        let id = s.desktop.id(frame.key).unwrap();
        s.prepare(id, frame.tree, self.fonts)?;
        let mut list =
            self.controls
                .draw(frame.tree, painter, gpu.device(), gpu.queue(), |item| {
                    s.look(id, item)
                })?;
        s.desktop
            .dock(id)
            .unwrap()
            .paint_hint(frame.tree, &mut list);
        if let Some(h) = s.desktop.hint(id) {
            h.paint(frame.tree, &mut list);
        }
        if let Some((phase, report)) = s.record(id, frame.tree) {
            let mode = if self.boot { "restart" } else { "drag" };
            let (bytes, _) = native::capture(gpu, painter, &list)?;
            fs::write(self.out.join(format!("{mode}-{phase}.rgba")), bytes)
                .map_err(|e| e.to_string())?;
            let info = frame.info;
            println!(
                "phase={phase} {report} size={}x{} scale={} request={:?} latency={}",
                info.size.width,
                info.size.height,
                info.scale_factor,
                frame.configuration.present_mode,
                frame.configuration.desired_maximum_frame_latency
            );
        }
        frame.paint(painter, &list)?;
        Ok(())
    }
}
fn main() -> Result<(), String> {
    let out = PathBuf::from(
        std::env::var_os("XGC_WINDOWS_OUTPUT").ok_or("Set the verification folder.")?,
    );
    let mut args = std::env::args().skip(1);
    let size = match args.next().as_deref() {
        Some("1280") => [1280, 720],
        Some("1440") => [1440, 900],
        Some("1920") => [1920, 1080],
        _ => return Err("Choose a verification size.".into()),
    };
    let boot = match args.next().as_deref() {
        Some("drag") => false,
        Some("restart") => true,
        _ => return Err("Choose a launch mode.".into()),
    };
    let fonts = install(Sources::Bundled)?;
    let mut app = App {
        out,
        size,
        boot,
        fonts: &fonts,
        controls: ControlPainter::new(&fonts),
        view: None,
    };
    native::run(&mut app)?;
    assert_eq!(fonts.system_queries(), 0);
    Ok(())
}
