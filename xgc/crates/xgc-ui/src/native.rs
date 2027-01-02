//! 编辑器原生事件循环。仅由系统重绘、应用请求或有截止时间的交换链重试唤醒。
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::WidgetTree;
mod input;
pub use input::ViewInput;
pub use winit::event::{MouseScrollDelta, TouchPhase};
pub use winit::keyboard::KeyCode as PhysicalKey;
mod surface;
use surface::Screen;

pub use surface::{Frame, Graphics, WindowInfo};
pub use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
pub use winit::event::WindowEvent;
pub use winit::window::{Window, WindowAttributes};

/// 首窗选卡由编辑器提供，UI 不依赖渲染器、宿主或游戏世界。
pub type Selection = (wgpu::Instance, wgpu::Adapter, wgpu::Surface<'static>);
pub type SelectAdapter = fn(Arc<Window>) -> Result<Selection, String>;

/// 不复用系统窗口句柄，防止关闭前发出的后台结果落到新窗口。
#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct WindowKey(u64);

pub enum Event<M> {
    Started,
    Message(M),
    /// CloseRequested 交由应用确认后调用 close，Destroyed 表示系统已销毁窗口。
    Window(WindowKey, WindowEvent),
    Presented(WindowKey),
    /// 控件已经处理，应用可取走行为排队的意图，不再重复分发原始按键。
    Input(WindowKey),
}

pub trait Application {
    type Message: Send + 'static;

    fn event(
        &mut self,
        windows: &mut Windows<'_, Self::Message>,
        event: Event<Self::Message>,
    ) -> Result<(), String>;
    /// 控件树之外的嵌入视图可接收设备事件。已消费时只通知应用，不再给树派发。
    fn route_input(&mut self, _key: WindowKey, _tree: &mut WidgetTree, _input: ViewInput) -> bool {
        false
    }

    /// 所有窗口分发完输入后调用一次。返回最早的下次唤醒时刻，空闲时等待系统事件。
    /// 绘制和重试某一个窗口不单独运行应用逻辑。
    fn update(
        &mut self,
        _windows: &mut Windows<'_, Self::Message>,
        _now: Instant,
    ) -> Result<Option<Instant>, String> {
        Ok(None)
    }

    fn draw(&mut self, frame: Frame<'_>) -> Result<(), String>;
}

enum Signal<M> {
    Message(M),
    GraphicsError(String),
}

/// 后台任务只持有投递端，不持有事件循环、控件或窗口。
pub struct Sender<M: 'static>(EventLoopProxy<Signal<M>>);

impl<M: 'static> Clone for Sender<M> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<M: 'static> Sender<M> {
    pub fn send(&self, message: M) -> Result<(), M> {
        self.0
            .send_event(Signal::Message(message))
            .map_err(|err| match err.0 {
                Signal::Message(m) => m,
                Signal::GraphicsError(_) => unreachable!("只投递了应用消息"),
            })
    }
}

struct State<M: 'static> {
    screens: BTreeMap<WindowKey, Screen>,
    started_at: Instant,
    clipboard: crate::input::DesktopClipboard,
    gpu: Option<Graphics>,
    select: SelectAdapter,
    sender: Sender<M>,
    turns: u64,
    last_key: u64,
    suspended: bool,
}

/// 窗口操作只在主线程的事件回调内有效。
pub struct Windows<'a, M: 'static> {
    active: &'a ActiveEventLoop,
    state: &'a mut State<M>,
}

impl<M: Send + 'static> Windows<'_, M> {
    pub fn open(&mut self, attributes: WindowAttributes) -> Result<WindowKey, String> {
        let state = &mut self.state;
        if state.suspended {
            return Err("Cannot open a window while the application is suspended.".into());
        }
        let window = Arc::new(
            self.active
                .create_window(attributes)
                .map_err(|e| format!("Could not open the editor window. {e}"))?,
        );
        let surface = if let Some(gpu) = &state.gpu {
            gpu.create_surface(&window)?
        } else {
            let (instance, adapter, surface) = (state.select)(window.clone())?;
            let sender = state.sender.clone();
            state.gpu = Some(Graphics::new(instance, adapter, move |message| {
                let _ = sender.0.send_event(Signal::GraphicsError(message));
            })?);
            surface
        };
        let gpu = state.gpu.as_ref().expect("首窗已初始化设备");
        let screen = Screen::new(window, surface, gpu)?;
        state.last_key = state
            .last_key
            .checked_add(1)
            .ok_or("Window limit reached.")?;
        let key = WindowKey(state.last_key);
        screen.redraw();
        state.screens.insert(key, screen);
        Ok(key)
    }

    pub fn close(&mut self, key: WindowKey) -> bool {
        if let Some(mut s) = self.state.screens.remove(&key) {
            s.interrupt();
            true
        } else {
            false
        }
    }

    pub fn window(&self, key: WindowKey) -> Option<&Window> {
        self.state.screens.get(&key).map(|s| s.window.as_ref())
    }

    pub fn info(&self, key: WindowKey) -> Option<WindowInfo> {
        self.state.screens.get(&key).map(|s| s.info)
    }

    pub fn tree(&mut self, key: WindowKey) -> Option<&mut WidgetTree> {
        self.state.screens.get_mut(&key).map(|s| &mut s.tree)
    }

    /// 只有同时存活的两个窗口可以转移正文。窗口失效时不借出任一棵树。
    pub fn trees(
        &mut self,
        from: WindowKey,
        to: WindowKey,
    ) -> Option<(&mut WidgetTree, &mut WidgetTree)> {
        if from == to
            || !self.state.screens.contains_key(&from)
            || !self.state.screens.contains_key(&to)
        {
            return None;
        }
        let (a, b) = self.state.pair(from, to);
        Some((&mut a.tree, &mut b.tree))
    }

    pub fn graphics(&self) -> Option<&Graphics> {
        self.state.gpu.as_ref()
    }

    /// 实际事件轮次，便于和每窗提交数一起检查静止时的唤醒。
    pub fn event_loop_turns(&self) -> u64 {
        self.state.turns
    }

    pub fn sender(&self) -> Sender<M> {
        self.state.sender.clone()
    }

    pub fn redraw(&self, key: WindowKey) {
        if !self.state.suspended {
            if let Some(screen) = self.state.screens.get(&key) {
                screen.redraw();
            }
        }
    }

    /// 系统撤销呈现目标时只释放这个窗口的表面。下次可绘制时使用原设备重建。
    pub fn invalidate_surface(&mut self, key: WindowKey) {
        if let Some(screen) = self.state.screens.get_mut(&key) {
            screen.discard_surface();
            self.redraw(key);
        }
    }
}

struct Driver<'a, A: Application> {
    app: &'a mut A,
    state: State<A::Message>,
    error: Option<String>,
    started: bool,
}

impl<A: Application> Driver<'_, A> {
    fn fail(&mut self, active: &ActiveEventLoop, error: String) {
        self.error.get_or_insert(error);
        active.exit();
    }

    fn notify_input(&mut self, active: &ActiveEventLoop, changed: Vec<WindowKey>) {
        for key in changed {
            if let Some(screen) = self.state.screens.get(&key) {
                screen.redraw();
                self.dispatch(active, Event::Input(key));
            }
        }
    }

    fn dispatch(&mut self, active: &ActiveEventLoop, event: Event<A::Message>) {
        if active.exiting() {
            return;
        }
        let mut windows = Windows {
            active,
            state: &mut self.state,
        };
        if let Err(e) = self.app.event(&mut windows, event) {
            self.fail(active, e);
        } else if self.started && self.state.screens.is_empty() {
            active.exit();
        }
    }
}

impl<A: Application> ApplicationHandler<Signal<A::Message>> for Driver<'_, A> {
    fn new_events(&mut self, _: &ActiveEventLoop, _: winit::event::StartCause) {
        self.state.turns += 1;
    }

    fn resumed(&mut self, active: &ActiveEventLoop) {
        self.state.suspended = false;
        if !self.started {
            self.started = true;
            self.dispatch(active, Event::Started);
        } else {
            for screen in self.state.screens.values_mut() {
                screen.resume();
                screen.tree.window_focus(screen.window.has_focus());
            }
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.state.suspended = true;
        for screen in self.state.screens.values_mut() {
            screen.interrupt();
            screen.discard_surface();
        }
    }

    fn user_event(&mut self, active: &ActiveEventLoop, signal: Signal<A::Message>) {
        match signal {
            Signal::Message(m) => self.dispatch(active, Event::Message(m)),
            Signal::GraphicsError(e) => self.fail(active, e),
        }
    }

    fn window_event(&mut self, active: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if active.exiting() {
            return;
        }
        let Some((&key, screen)) = self.state.screens.iter().find(|(_, s)| s.window.id() == id)
        else {
            return;
        };
        if let Some(owner) = self.state.release_before_press(&screen.device, &event) {
            let changed = self.state.finish_gesture(owner);
            self.notify_input(active, changed);
            if active.exiting() {
                return;
            }
        }
        // 松手回调可能已关闭窗口、转移正文或改变布局。新按下只命中仍存在的窗口。
        let Some(screen) = self.state.screens.get_mut(&key) else {
            return;
        };
        match event {
            WindowEvent::RedrawRequested => {
                if self.state.suspended {
                    return;
                }
                let gpu = self.state.gpu.as_ref().expect("窗口持有设备");
                match screen.present(key, gpu, self.app) {
                    Ok(true) => self.dispatch(active, Event::Presented(key)),
                    Ok(false) => {}
                    Err(e) => self.fail(active, e),
                }
            }
            WindowEvent::Destroyed => {
                screen.interrupt();
                self.state.screens.remove(&key);
                self.dispatch(active, Event::Window(key, event));
            }
            _ => {
                screen.update(&event);
                let routed = self.state.view_input(key, &event).is_some_and(|input| {
                    let tree = &mut self.state.screens.get_mut(&key).unwrap().tree;
                    self.app.route_input(key, tree, input)
                });
                if routed || self.state.input(key, &event) {
                    self.state.screens[&key].redraw();
                    self.dispatch(active, Event::Input(key));
                } else {
                    self.dispatch(active, Event::Window(key, event));
                }
            }
        }
    }

    fn about_to_wait(&mut self, active: &ActiveEventLoop) {
        let mut next = None;
        if !self.state.suspended {
            let changed = self.state.finish_input();
            self.notify_input(active, changed);
            if active.exiting() {
                return;
            }
            let now = Instant::now();
            let mut windows = Windows {
                active,
                state: &mut self.state,
            };
            match self.app.update(&mut windows, now) {
                Ok(deadline) => next = deadline,
                Err(error) => return self.fail(active, error),
            }
            if self.state.screens.is_empty() {
                active.exit();
                return;
            }
            for screen in self.state.screens.values_mut() {
                screen.sync_ime();
                if let Some(deadline) = screen.retry_deadline(now) {
                    next = Some(deadline.min(next.unwrap_or(deadline)));
                }
            }
        }
        active.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        for screen in self.state.screens.values_mut() {
            screen.interrupt();
        }
        self.state.screens.clear();
    }
}

/// 必须在进程主线程调用。关闭最后一个窗口后返回，设备故障通过同一出口报告。
pub fn run<A: Application>(app: &mut A, select: SelectAdapter) -> Result<(), String> {
    let events = EventLoop::<Signal<A::Message>>::with_user_event()
        .build()
        .map_err(|e| format!("Could not start the editor event loop. {e}"))?;
    events.set_control_flow(ControlFlow::Wait);
    let mut driver = Driver {
        app,
        state: State {
            screens: BTreeMap::new(),
            started_at: Instant::now(),
            clipboard: Default::default(),
            gpu: None,
            select,
            sender: Sender(events.create_proxy()),
            turns: 0,
            last_key: 0,
            suspended: false,
        },
        error: None,
        started: false,
    };
    events
        .run_app(&mut driver)
        .map_err(|e| format!("The editor event loop failed. {e}"))?;
    driver.error.map_or(Ok(()), Err)
}
