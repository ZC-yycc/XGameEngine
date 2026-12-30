//! 原生事件循环持有窗口和交换链。获取成功后才推进时间，避免丢失要截图的固定步。
use super::*;
use std::sync::Arc;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::PhysicalKey,
    window::{Window, WindowId},
};
use xgc_render::GpuContext;
use xgc_sim::DEFAULT_UI_VIEWPORT;

pub(super) fn open(player: &mut PlayerApp, title: &str, icon: Option<Icon>) -> Result<(), String> {
    if let Some(err) = player.error.take() {
        return Err(err);
    }
    let events = EventLoop::new().map_err(|e| e.to_string())?;
    let mut app = Application {
        player,
        title,
        icon,
        screen: None,
        cursor: None,
        occluded: false,
        next_frame: Instant::now(),
    };
    events.run_app(&mut app).map_err(|e| e.to_string())?;
    app.player.error.take().map_or(Ok(()), Err)
}

struct Screen {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: GpuContext,
    /// 仅冻结模拟的菜单可复用。游戏内计时提示和诊断每帧从当前世界构建。
    overlay: Option<menu::Overlay>,
    /// 只在设置暂停期间保留一张已合成的场景，绝不把菜单本身烘进背景。
    paused_scene: Option<wgpu::Texture>,
}

impl Screen {
    fn new(
        events: &ActiveEventLoop,
        title: &str,
        icon: Option<Icon>,
        player: &mut PlayerApp,
    ) -> Result<Self, String> {
        let [width, height] = player
            .replay
            .as_ref()
            .map_or(DEFAULT_UI_VIEWPORT, |r| r.state.viewport());
        let attrs = Window::default_attributes()
            .with_title(title)
            .with_window_icon(icon)
            .with_inner_size(PhysicalSize::new(width, height))
            .with_min_inner_size(PhysicalSize::new(width.min(640), height.min(360)))
            .with_resizable(player.replay.is_none());
        let window = Arc::new(events.create_window(attrs).map_err(|e| e.to_string())?);
        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or("找不到支持游戏窗口的图形设备")?;
        let caps = surface.get_capabilities(&adapter);
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or("无法创建交换链")?;
        config.format = caps
            .formats
            .into_iter()
            .find(|format| {
                matches!(
                    format,
                    wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
                )
            })
            .ok_or("游戏窗口需要支持 sRGB 的交换链")?;
        config.present_mode = wgpu::PresentMode::Fifo;
        // 交换链只保证可作为渲染目标。只有支持复制写入时才申请暂停帧。
        if player.replay.is_none() && caps.usages.contains(wgpu::TextureUsages::COPY_DST) {
            config.usage |= wgpu::TextureUsages::COPY_DST;
        }
        if player
            .replay
            .as_ref()
            .is_some_and(|r| r.state.has_captures())
        {
            if !caps.usages.contains(wgpu::TextureUsages::COPY_SRC) {
                return Err("交换链不支持回放截图".into());
            }
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("xgc-player"),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            },
            None,
        ))
        .map_err(|e| e.to_string())?;
        let gpu = GpuContext::from_arc(
            Arc::new(device),
            Arc::new(queue),
            adapter.get_info(),
            xgc_render::preferred_sample_count(&adapter),
        );
        if let Some(r) = &player.replay {
            r.state.record_gpu(&gpu)?;
        }
        let mut screen = Self {
            window,
            surface,
            config,
            gpu,
            overlay: None,
            paused_scene: None,
        };
        screen.resize(player, screen.window.inner_size());
        Ok(screen)
    }

    fn resize(&mut self, player: &mut PlayerApp, size: PhysicalSize<u32>) {
        self.overlay = None;
        self.paused_scene = None;
        self.config.width = size.width;
        self.config.height = size.height;
        player.last_update = None;
        player.menu.clear_capture();
        player.input.resize(size.into());
        if !self.drawable() {
            return;
        }
        self.surface.configure(self.gpu.device(), &self.config);
        if let Some(renderer) = &mut player.renderer {
            renderer.reset_taa_history();
        }
        self.window.request_redraw();
    }

    fn drawable(&self) -> bool {
        self.config.width > 0 && self.config.height > 0
    }

    fn draw(&mut self, player: &mut PlayerApp) -> Result<Duration, String> {
        if let Some(replay) = &player.replay {
            let [w, h] = replay.state.viewport();
            if [self.config.width, self.config.height] != [w, h] {
                return Err(format!(
                    "回放要求 {w}×{h}，实际窗口为 {}×{}，请改用无头回放",
                    self.config.width, self.config.height
                ));
            }
        }
        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.resize(player, self.window.inner_size());
                return Ok(Duration::from_millis(16));
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(Duration::from_millis(16)),
            Err(err) => return Err(format!("获取游戏帧失败：{err}")),
        };
        let now = Instant::now();
        let elapsed = player
            .last_update
            .replace(now)
            .map_or(Duration::ZERO, |previous| {
                now.saturating_duration_since(previous)
            });
        let before = player.frames;
        if player.replay.is_none() && !player.modal() && self.window.has_focus() {
            let sample = player.input.controller_sample();
            player.gameplay_pad(sample);
        }
        let wait = player.tick(elapsed).unwrap_or(Duration::from_millis(50));
        let runner = player.runner.as_ref().ok_or("窗口没有运行世界")?;
        let renderer = player.renderer.as_mut().ok_or("窗口没有渲染器")?;
        if std::mem::take(&mut player.quality_changed) {
            let (render, quality) = player.render_settings;
            self.paused_scene = None;
            renderer.apply_project_settings(&self.gpu, render, quality);
            renderer.reset_taa_history();
        }
        if player.settings.is_open() && self.config.usage.contains(wgpu::TextureUsages::COPY_DST) {
            // 设置草稿不改变运行世界。暂停中焦点和拖动只需复制背景并画上新菜单。
            if self.paused_scene.is_none() {
                let scene = self.gpu.device().create_texture(&wgpu::TextureDescriptor {
                    label: Some("xgc-paused-scene"),
                    size: frame.texture.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: frame.texture.format(),
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                crate::view::render_to(renderer, &self.gpu, &scene, runner)?;
                self.paused_scene = Some(scene);
            }
            let scene = self.paused_scene.as_ref().unwrap();
            let mut encoder =
                self.gpu
                    .device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("xgc-paused-background"),
                    });
            encoder.copy_texture_to_texture(
                scene.as_image_copy(),
                frame.texture.as_image_copy(),
                scene.size(),
            );
            self.gpu.queue().submit(Some(encoder.finish()));
        } else {
            self.paused_scene = None;
            crate::view::render_to(renderer, &self.gpu, &frame.texture, runner)?;
        }
        if let Some(replay) = &mut player.replay {
            replay.renders += 1;
            if before != player.frames && replay.state.captures(player.frames) {
                replay
                    .state
                    .capture(player.frames, &self.gpu, &frame.texture, runner)?;
            }
        } else if player.has_overlay() {
            let size = [self.config.width, self.config.height];
            let transient;
            let ui = if player.modal() {
                self.overlay.get_or_insert_with(|| player.overlay(size))
            } else {
                transient = player.overlay(size);
                &transient
            };
            player
                .renderer
                .as_mut()
                .unwrap()
                .render_ui(&self.gpu, &frame.texture, &ui.world, runner.game_text())
                .map_err(|e| e.to_string())?;
        }
        self.window.pre_present_notify();
        frame.present();
        Ok(wait)
    }
}

struct Application<'a> {
    player: &'a mut PlayerApp,
    title: &'a str,
    icon: Option<Icon>,
    screen: Option<Screen>,
    cursor: Option<[f32; 2]>,
    occluded: bool,
    next_frame: Instant,
}

impl ApplicationHandler for Application<'_> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.screen.is_none() {
            match Screen::new(events, self.title, self.icon.take(), self.player) {
                Ok(screen) => self.screen = Some(screen),
                Err(error) => {
                    self.player.fail(error);
                    events.exit();
                }
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let Some(screen) = self
            .screen
            .as_mut()
            .filter(|s| s.drawable() && !self.occluded)
        {
            // 暂停时没有世界步、动画或倒计时。仍处理系统重绘、窗口恢复及实际的控件变化。
            if self.player.modal() && self.player.replay.is_none() {
                if cfg!(windows) && self.player.settings.is_open() && screen.window.has_focus() {
                    // 只采样手柄。没有动作时无需重画暂停的游戏，也不能推进模拟。
                    let sample = self.player.input.controller_sample();
                    let delay = if sample.is_some() { 16 } else { 250 };
                    if self.player.menu_pad(sample) {
                        screen.overlay = None;
                        if !self.player.settings.is_open() {
                            screen.paused_scene = None;
                        }
                        screen.window.request_redraw();
                    }
                    events.set_control_flow(ControlFlow::WaitUntil(
                        Instant::now() + Duration::from_millis(delay),
                    ));
                } else {
                    events.set_control_flow(ControlFlow::Wait);
                }
            } else if self.next_frame <= Instant::now() {
                screen.window.request_redraw();
                events.set_control_flow(ControlFlow::Wait);
            } else {
                events.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
            }
        } else {
            events.set_control_flow(ControlFlow::Wait);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(screen) = self.screen.as_mut().filter(|s| s.window.id() == id) else {
            return;
        };
        let player = &mut self.player;
        let size = [screen.config.width, screen.config.height];
        let was_modal = player.modal();
        match event {
            WindowEvent::CloseRequested => {
                if player.can_close() {
                    events.exit();
                    return;
                }
            }
            WindowEvent::Resized(size) => {
                screen.resize(player, size);
                self.cursor = None;
            }
            WindowEvent::Occluded(hidden) => {
                self.occluded = hidden && player.replay.is_none();
                if self.occluded {
                    player.input.lose_focus();
                    player.menu.clear_capture();
                }
                player.last_update = None;
            }
            WindowEvent::RedrawRequested if screen.drawable() && !self.occluded => {
                let start = Instant::now();
                match screen.draw(player) {
                    Ok(wait) => self.next_frame = start + wait,
                    Err(err) => {
                        player.fail(err);
                        events.exit();
                    }
                }
                if player.replay_finished() {
                    events.exit();
                }
                return;
            }
            _ if player.replay.is_some() => return,
            WindowEvent::Focused(false) => {
                self.cursor = None;
                player.input.lose_focus();
                player.menu.clear_capture();
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    player.hardware_key(key, event.state.is_pressed(), event.repeat);
                }
            }
            WindowEvent::Touch(contact) => {
                use window::TouchPhase;
                let phase = match contact.phase {
                    winit::event::TouchPhase::Started => TouchPhase::Start,
                    winit::event::TouchPhase::Moved => TouchPhase::Move,
                    winit::event::TouchPhase::Ended => TouchPhase::End,
                    winit::event::TouchPhase::Cancelled => TouchPhase::Cancel,
                };
                let pos = [contact.location.x as f32, contact.location.y as f32];
                let point = ((0.0..size[0] as f32).contains(&pos[0])
                    && (0.0..size[1] as f32).contains(&pos[1]))
                .then_some(pos);
                self.cursor = None;
                if player.modal() {
                    let layout = screen.overlay.get_or_insert_with(|| player.overlay(size));
                    player.overlay_touch(layout, contact.id, phase, point);
                } else {
                    let force = contact.force.map_or(0., |f| f.normalized() as f32);
                    player.input.touch(contact.id, phase, point, force);
                }
            }
            // 平台可能为主触点另发鼠标事件。触摸接管期间不允许它们再次点击。
            WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput {
                button: MouseButton::Left,
                ..
            } if player.input.touching() || player.menu.touching() => return,
            WindowEvent::CursorMoved { position, .. } => {
                let point = [position.x as f32, position.y as f32];
                self.cursor = (position.x >= 0.
                    && position.y >= 0.
                    && position.x < f64::from(size[0])
                    && position.y < f64::from(size[1]))
                .then_some(point);
                if player.modal() {
                    let layout = screen.overlay.get_or_insert_with(|| player.overlay(size));
                    if !player.hover(layout, self.cursor) {
                        return;
                    }
                } else {
                    player.input.move_to(self.cursor);
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = None;
                player.input.move_to(None);
                // 指针移出只取消鼠标捕获。键盘仍有焦点，正在等待的新键应继续接收。
                player.menu.cursor_left();
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if player.modal() {
                    if button == MouseButton::Left {
                        let layout = screen.overlay.get_or_insert_with(|| player.overlay(size));
                        player.overlay_click(
                            layout,
                            self.cursor.unwrap_or([-1., -1.]),
                            state.is_pressed(),
                        );
                    }
                } else {
                    let button = match button {
                        MouseButton::Left => xgc_sim::MouseButton::Left,
                        MouseButton::Middle => xgc_sim::MouseButton::Middle,
                        MouseButton::Right => xgc_sim::MouseButton::Right,
                        _ => return,
                    };
                    player.input.move_to(self.cursor);
                    player.input.button(button, state.is_pressed());
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let delta = match delta {
                    MouseScrollDelta::LineDelta(x, y) => [x * 8., y * 8.],
                    MouseScrollDelta::PixelDelta(p) => [p.x as f32, p.y as f32],
                };
                if player.modal() {
                    player.scroll(delta[1]);
                } else {
                    player.input.wheel(delta);
                }
            }
            _ => return,
        }
        if player.should_exit() {
            events.exit();
        } else if was_modal || player.modal() {
            if !player.settings.is_open() {
                screen.paused_scene = None;
            }
            screen.overlay = None;
            screen.window.request_redraw();
        }
    }
}
