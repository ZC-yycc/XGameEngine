//! UI11 开发态检查入口。默认打开实窗，--verify 在同一套树上驱动三档交互。
#[path = "ui_inspector/actions.rs"]
mod actions;
#[path = "ui_inspector/screen.rs"]
mod screen;
use screen::Screen;
use xgc_editor::native::{
    self,
    fonts::{install, Sources},
};
use xgc_ui::{
    draw::Painter,
    native::{Application, Event, Frame, LogicalSize, Window, WindowEvent, Windows},
    text::Fonts,
    visual::ControlPainter,
};

struct App<'a> {
    screen: Option<Screen>,
    fonts: &'a Fonts,
    painter: Option<Painter>,
    controls: ControlPainter<'a>,
    smoke: bool,
}
impl Application for App<'_> {
    type Message = ();
    fn event(&mut self, w: &mut Windows<'_, ()>, event: Event<()>) -> Result<(), String> {
        match event {
            Event::Started => {
                let key = w.open(
                    Window::default_attributes()
                        .with_title("XGC Control Inspector")
                        .with_inner_size(LogicalSize::new(1280., 720.))
                        .with_min_inner_size(LogicalSize::new(1040., 640.)),
                )?;
                self.screen = Some(Screen::build(w.tree(key).unwrap())?);
                self.painter = Some(Painter::new(w.graphics().unwrap().device()));
            }
            Event::Window(k, WindowEvent::CloseRequested) => {
                w.close(k);
            }
            Event::Presented(k) if self.smoke => {
                println!("presented {}", self.screen.as_ref().unwrap().panel.name());
                w.close(k);
            }
            _ => {}
        }
        Ok(())
    }
    fn draw(&mut self, mut frame: Frame<'_>) -> Result<(), String> {
        let s = self.screen.as_mut().unwrap();
        let size = frame.info.size;
        s.sync(
            frame.tree,
            self.fonts,
            [size.width, size.height],
            frame.info.scale_factor,
        )?;
        let painter = self.painter.as_mut().unwrap();
        let list = self.controls.draw(
            frame.tree,
            painter,
            frame.gpu.device(),
            frame.gpu.queue(),
            |id| s.look(id),
        )?;
        frame.paint(painter, &list)?;
        Ok(())
    }
}
fn main() -> Result<(), String> {
    let fonts = install(Sources::Bundled)?;
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("--verify") {
        return actions::run(&fonts);
    }
    native::run(&mut App {
        screen: None,
        fonts: &fonts,
        painter: None,
        controls: ControlPainter::new(&fonts),
        smoke: mode.as_deref() == Some("--smoke"),
    })
}
