//! UI05 实窗验收。只打开本进程的测试窗口，不读取工程或更改个人配置。
use std::time::{Duration, Instant};
use xgc_editor::native;
use xgc_render::GpuContext;
use xgc_ui::native::{
    Application, Event, Frame, PhysicalPosition, PhysicalSize, Window, WindowEvent, WindowInfo,
    WindowKey, Windows,
};
use xgc_ui::{
    draw::{Color, DrawList, Icon, Painter},
    layout::Pixels,
    WidgetId,
};

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
enum Stage {
    #[default]
    First,
    Both,
    Idle,
    Wake,
    Resize(usize),
    Minimize(usize),
    Hidden(usize),
    Restore(usize),
    Rebuild,
    Survivor,
    DeviceLoss,
    Finished,
}

#[derive(Default)]
struct Probe {
    stage: Stage,
    keys: Vec<WindowKey>,
    roots: Vec<WidgetId>,
    frames: [u64; 2],
    drawn: [Option<PhysicalSize<u32>>; 2],
    before: [u64; 2],
    turns: u64,
    quiet: Option<Instant>,
    scene: Option<GpuContext>,
    painter: Option<Painter>,
    ticks: u32,
    loss: bool,
    zero: [bool; 2],
}

type Desktop<'a> = Windows<'a, ()>;
const RESIZED: [PhysicalSize<u32>; 2] = [PhysicalSize::new(624, 378), PhysicalSize::new(454, 306)];

impl Probe {
    fn open(&mut self, windows: &mut Desktop<'_>, index: usize) -> Result<(), String> {
        let id = windows.open(
            Window::default_attributes()
                .with_title(["XGC Window Test A", "XGC Window Test B"][index])
                .with_active(false)
                .with_position(PhysicalPosition::new([16, 664][index], 56))
                .with_inner_size(PhysicalSize::new(512, 320)),
        )?;
        self.keys.push(id);
        self.roots.push(windows.tree(id).unwrap().root());
        if index == 0 {
            let graphics = windows.graphics().unwrap();
            let adapter = graphics.adapter().get_info();
            println!(
                "adapter={} backend={:?} type={:?}",
                adapter.name, adapter.backend, adapter.device_type
            );
            self.painter = Some(Painter::new(graphics.device()));
            self.scene = Some(native::scene_gpu(graphics));
        } else {
            assert_ne!(self.keys[0], self.keys[1]);
            assert_ne!(self.roots[0], self.roots[1]);
        }
        println!("open {id:?} {:?}", windows.info(id).unwrap());
        Ok(())
    }

    fn pair(&self, w: &Desktop<'_>) -> [WindowInfo; 2] {
        [0, 1].map(|i| w.info(self.keys[i]).unwrap())
    }

    fn resize(&mut self, w: &Desktop<'_>, i: usize) {
        self.stage = Stage::Resize(i);
        self.before = self.frames;
        let _ = w
            .window(self.keys[i])
            .unwrap()
            .request_inner_size(RESIZED[i]);
    }

    fn advance(&mut self, w: &mut Desktop<'_>) -> Result<(), String> {
        match self.stage {
            Stage::First if self.frames[0] != 0 => {
                if self.loss {
                    self.stage = Stage::DeviceLoss;
                    let d = w.graphics().unwrap().device();
                    let _ = d.poll(wgpu::Maintain::Wait);
                    println!("destroying the probe device after a successful presentation");
                    d.destroy();
                    let _ = d.poll(wgpu::Maintain::Wait);
                } else {
                    self.open(w, 1)?;
                    self.stage = Stage::Both;
                }
            }
            Stage::Both if self.frames[1] != 0 => {
                self.before = self.frames;
                self.turns = w.event_loop_turns();
                self.quiet = Some(Instant::now());
                self.stage = Stage::Idle;
            }
            Stage::Idle => {
                let elapsed = self.quiet.unwrap().elapsed();
                let turns = w.event_loop_turns() - self.turns;
                println!(
                    "idle {:?} turns={turns} before={:?} after={:?}",
                    elapsed, self.before, self.frames
                );
                assert!(elapsed >= Duration::from_millis(200));
                assert!(turns < 50, "静止时事件循环未休眠");
                assert_eq!(self.before, self.frames, "静止时重复提交");
                w.redraw(self.keys[1]);
                self.stage = Stage::Wake;
            }
            Stage::Wake if self.frames[1] > self.before[1] => {
                assert_eq!(self.frames[0], self.before[0]);
                println!("background wake {:?}", self.frames);
                self.resize(w, 0);
            }
            Stage::Resize(i) => {
                let info = self.pair(w);
                if self.frames[i] == self.before[i] || self.drawn[i] != Some(RESIZED[i]) {
                    return Ok(());
                }
                assert_eq!(info[i].size, RESIZED[i]);
                assert_eq!(info[1 - i].size, self.drawn[1 - i].unwrap());
                println!("resize {i} {:?}", info[i]);
                w.window(self.keys[i]).unwrap().set_minimized(true);
                self.stage = Stage::Minimize(i);
            }
            Stage::Minimize(i) => {
                let info = self.pair(w);
                let window = w.window(self.keys[i]).unwrap();
                if window.is_minimized() != Some(true) || info[i].drawable() {
                    return Ok(());
                }
                self.before = self.frames;
                // 强制投递系统重绘，验证即便收到消息也不能提交隐藏窗口。
                window.request_redraw();
                w.redraw(self.keys[1 - i]);
                println!("minimize {i} {:?}", info[i]);
                self.stage = Stage::Hidden(i);
            }
            Stage::Hidden(i) => {
                assert_eq!(self.frames[i], self.before[i]);
                if self.frames[1 - i] == self.before[1 - i] {
                    return Ok(());
                }
                println!(
                    "hidden {i} before={:?} after={:?}",
                    self.before, self.frames
                );
                w.window(self.keys[i]).unwrap().set_minimized(false);
                self.stage = Stage::Restore(i);
            }
            Stage::Restore(i) => {
                let info = self.pair(w);
                if self.frames[i] == self.before[i] || !info[i].drawable() {
                    return Ok(());
                }
                assert_eq!(self.drawn[i], Some(RESIZED[i]));
                assert_eq!(w.window(self.keys[i]).unwrap().is_minimized(), Some(false));
                println!("restore {i} {:?}", info[i]);
                if i == 0 {
                    self.resize(w, 1);
                } else {
                    self.before = self.frames;
                    w.invalidate_surface(self.keys[1]);
                    self.stage = Stage::Rebuild;
                }
            }
            Stage::Rebuild if self.frames[1] > self.before[1] => {
                let info = self.pair(w);
                assert_eq!(info[0].surface_generation, 1);
                assert_eq!(info[1].surface_generation, 2);
                println!("recreated B on the same device {info:?}");
                self.before = self.frames;
                assert!(w.close(self.keys[0]));
                assert!(w.tree(self.keys[0]).is_none());
                assert!(!w.close(self.keys[0]));
                w.redraw(self.keys[0]);
                w.redraw(self.keys[1]);
                self.stage = Stage::Survivor;
            }
            Stage::Survivor if self.frames[1] > self.before[1] => {
                assert_eq!(self.frames[0], self.before[0]);
                assert!(w.window(self.keys[0]).is_none());
                assert_eq!(w.info(self.keys[1]).unwrap().presented, self.frames[1]);
                assert!(w.close(self.keys[1]));
                println!(
                    "closed A then B, submitted={:?} zero_extent_observed={:?}",
                    self.frames, self.zero
                );
                self.stage = Stage::Finished;
            }
            _ => {}
        }
        Ok(())
    }
}

impl Application for Probe {
    type Message = ();
    fn event(&mut self, w: &mut Desktop<'_>, event: Event<()>) -> Result<(), String> {
        match event {
            Event::Started => {
                self.open(w, 0)?;
                let sender = w.sender();
                // 只有后台线程投递进度消息，主线程没有定时器或轮询。
                std::thread::spawn(move || loop {
                    std::thread::sleep(Duration::from_millis(320));
                    if sender.send(()).is_err() {
                        break;
                    }
                });
            }
            Event::Window(_, WindowEvent::CloseRequested | WindowEvent::Destroyed) => {
                return Err("Window test interrupted.".into())
            }
            Event::Window(key, WindowEvent::Resized(size))
                if size.width == 0 || size.height == 0 =>
            {
                self.zero[self.keys.iter().position(|id| *id == key).unwrap()] = true;
            }
            Event::Presented(key) => {
                let i = self.keys.iter().position(|id| *id == key).unwrap();
                self.frames[i] += 1;
                assert_eq!(self.frames[i], w.info(key).unwrap().presented);
            }
            Event::Message(()) => {
                self.ticks += 1;
                if self.ticks > 64 {
                    return Err(format!("Window test timed out at {:?}.", self.stage));
                }
                self.advance(w)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, mut frame: Frame<'_>) -> Result<(), String> {
        let i = self.keys.iter().position(|k| *k == frame.key).unwrap();
        let scene = self.scene.as_ref().unwrap();
        assert!(std::ptr::eq(scene.device(), frame.gpu.device().as_ref()));
        assert!(std::ptr::eq(scene.queue(), frame.gpu.queue().as_ref()));
        assert_eq!(frame.tree.root(), self.roots[i]);
        assert!(frame.info.drawable());
        assert!(frame.target.format().is_srgb());
        let size = PhysicalSize::new(frame.target.width(), frame.target.height());
        assert_eq!(size, frame.info.size);
        let config = frame.configuration;
        let request = (config.present_mode, config.desired_maximum_frame_latency);
        println!(
            "window={i} generation={} stage={:?} request={request:?} size={}x{}",
            frame.info.surface_generation, self.stage, config.width, config.height
        );
        // 获取纹理后用正常错误路径退出，避免在释放交换链时发生二次 panic。
        if request != (wgpu::PresentMode::AutoNoVsync, 1) {
            return Err(format!(
                "Unexpected editor presentation request {request:?}."
            ));
        }
        if config.format != frame.target.format()
            || (config.width, config.height) != (size.width, size.height)
        {
            return Err("The window texture does not match its surface configuration.".into());
        }
        let stats = frame.layout(Default::default(), &mut |_, _| {
            unreachable!("空窗口没有文字")
        })?;
        assert_eq!(
            frame.tree.geometry(self.roots[i]).unwrap().visible.size(),
            [size.width, size.height]
        );
        if self.drawn[i] != Some(size) {
            println!(
                "layout window={i} size={size:?} scale={} stats={stats:?}",
                frame.info.scale_factor
            );
        }
        self.drawn[i] = Some(size);
        let area = frame.tree.geometry(self.roots[i]).unwrap().visible;
        let mut list = DrawList::new(area.size());
        list.rect(area, [Color::rgb(48, 69, 89), Color::rgb(80, 56, 39)][i]);
        list.icon(
            Pixels {
                min: [12; 2],
                max: [36; 2],
            },
            [Icon::Cube, Icon::Camera][i],
            Color::WHITE,
        );
        let painted = frame.paint(self.painter.as_mut().unwrap(), &list)?;
        assert_eq!(painted.batches, 1);
        Ok(())
    }
}

fn main() -> Result<(), String> {
    let mut probe = Probe {
        loss: std::env::args().any(|s| s == "--device-loss"),
        ..Default::default()
    };
    let result = native::run(&mut probe);
    if probe.loss && probe.stage == Stage::DeviceLoss {
        let error = result.unwrap_err();
        println!("reported {error}");
        assert!(error.contains("Graphics device lost"));
        return Ok(());
    }
    result?;
    assert_eq!(probe.stage, Stage::Finished);
    Ok(())
}
