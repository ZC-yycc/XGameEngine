//! S1 与 S5 显式选择实窗测量时共用一条交换链合成路径。
//! 用与播放器相同的 egui-wgpu 原生纹理合成，直接观测交换链获取与 present 返回两个边界。

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_wgpu::{wgpu, Renderer, ScreenDescriptor};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::{
        pump_events::{EventLoopExtPumpEvents, PumpStatus},
        windows::EventLoopBuilderExtWindows,
    },
    window::{Window, WindowId},
};
use xgc_render::GpuContext;

use super::{HEIGHT, WIDTH};

const SIZE: PhysicalSize<u32> = PhysicalSize::new(WIDTH, HEIGHT);

#[derive(Default)]
struct App {
    title: &'static str,
    window: Option<Arc<Window>>,
    unavailable: bool,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.window.get_or_insert_with(|| {
            let attr = Window::default_attributes()
                .with_title(self.title)
                .with_active(false)
                .with_inner_size(SIZE)
                .with_resizable(false);
            Arc::new(events.create_window(attr).expect("无法打开测量窗口"))
        });
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => events.exit(),
            WindowEvent::Occluded(value) => self.unavailable = value,
            _ => {}
        }
    }
}

pub(super) struct Display {
    surface: wgpu::Surface<'static>,
    compose_label: &'static str,
    events: EventLoop<()>,
    app: App,
    painter: Renderer,
    ui: egui::Context,
    image: Option<egui::TextureId>,
}

pub(super) struct Acquired {
    frame: wgpu::SurfaceTexture,
    wait: Duration,
}

pub(super) struct Presentation {
    pub acquire: Duration,
    pub composite: Duration,
    pub present: Duration,
    pub end: Instant,
}

impl Display {
    pub(super) fn open(
        title: &'static str,
        compose_label: &'static str,
        capture: bool,
    ) -> (Self, GpuContext) {
        let mut events = EventLoop::builder().with_any_thread(true).build().unwrap();
        let mut app = App {
            title,
            ..Default::default()
        };
        events.pump_app_events(Some(Duration::ZERO), &mut app);
        let window = app.window.as_ref().expect("未收到窗口恢复事件");
        assert_eq!(window.inner_size(), SIZE);
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone()).unwrap();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("实窗测量需要支持交换链的 GPU");
        let mut config = surface.get_default_config(&adapter, WIDTH, HEIGHT).unwrap();
        let caps = surface.get_capabilities(&adapter);
        config.format = egui_wgpu::preferred_framebuffer_format(&caps.formats).unwrap();
        config.present_mode = wgpu::PresentMode::Fifo;
        if capture {
            assert!(
                caps.usages.contains(wgpu::TextureUsages::COPY_SRC),
                "当前交换链无法回读合成结果"
            );
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("xgc-bench-surface"),
                required_features: wgpu::Features::TIMESTAMP_QUERY,
                ..Default::default()
            },
            None,
        ))
        .expect("窗口测量要求设备时间戳");
        surface.configure(&device, &config);
        let painter = Renderer::new(&device, config.format, None, 1, true);
        let gpu = GpuContext::from_arc(
            Arc::new(device),
            Arc::new(queue),
            adapter.get_info(),
            xgc_render::preferred_sample_count(&adapter),
        );
        let refresh = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz());
        println!(
            "{title} refresh_millihertz={refresh:?} window={WIDTH}x{HEIGHT} surface={:?} present_mode={:?}",
            config.format, config.present_mode
        );
        let display = Self {
            surface,
            compose_label,
            events,
            app,
            painter,
            ui: egui::Context::default(),
            image: None,
        };
        (display, gpu)
    }

    // 保持与播放器相同的 60 Hz 固定步节奏。慢帧不丢步，也不把后续目标整体后移。
    pub(super) fn start_frame(&mut self, zero: Instant, step: usize) -> Instant {
        let deadline = zero + Duration::from_secs_f64(step as f64 / 60.0);
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        let start = Instant::now();
        self.pump();
        start
    }

    pub(super) fn pump(&mut self) {
        let status = self
            .events
            .pump_app_events(Some(Duration::ZERO), &mut self.app);
        assert!(matches!(status, PumpStatus::Continue), "测试窗口关闭");
        let window = self.app.window.as_ref().unwrap();
        assert_eq!(window.inner_size(), SIZE, "客户区改变");
        assert!(
            !self.app.unavailable
                && window.is_visible() != Some(false)
                && window.is_minimized() != Some(true),
            "窗口不可见"
        );
    }

    // 连续渲染时可提前取帧，避免把等待上一轮刷新计入本轮 GPU 首尾跨度。
    pub(super) fn acquire(&self) -> Acquired {
        let start = Instant::now();
        let frame = self
            .surface
            .get_current_texture()
            .expect("获取交换链图像失败");
        Acquired {
            frame,
            wait: start.elapsed(),
        }
    }

    pub(super) fn present(
        &mut self,
        gpu: &GpuContext,
        scene: &wgpu::Texture,
        ready: Option<Acquired>,
        readback: Option<&mut Vec<u8>>,
    ) -> Presentation {
        assert_eq!((scene.width(), scene.height()), (WIDTH, HEIGHT));
        let device = gpu.device();
        let image = *self.image.get_or_insert_with(|| {
            self.painter.register_native_texture(
                device,
                &scene.create_view(&Default::default()),
                wgpu::FilterMode::Linear,
            )
        });
        let screen = ScreenDescriptor {
            size_in_pixels: [WIDTH, HEIGHT],
            pixels_per_point: 1.0,
        };
        let rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let input = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        let output = self.ui.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none())
                .show(ctx, |ui| {
                    ui.put(rect, egui::Image::new((image, rect.size())));
                });
        });
        let jobs = self.ui.tessellate(output.shapes, output.pixels_per_point);
        assert!(jobs.iter().any(|job| matches!(&job.primitive,
            egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == image && !mesh.indices.is_empty())));
        let mut encoder = device.create_command_encoder(&Default::default());
        for (id, delta) in &output.textures_delta.set {
            self.painter.update_texture(device, gpu.queue(), *id, delta);
        }
        let commands =
            self.painter
                .update_buffers(device, gpu.queue(), &mut encoder, &jobs, &screen);
        let Acquired { frame, wait } = ready.unwrap_or_else(|| self.acquire());
        let acquired = Instant::now();
        let view = frame.texture.create_view(&Default::default());
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(self.compose_label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: gpu.pass_timestamps(self.compose_label),
                occlusion_query_set: None,
            });
            self.painter
                .render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        gpu.queue()
            .submit(commands.into_iter().chain([encoder.finish()]));
        for id in output.textures_delta.free {
            self.painter.free_texture(&id);
        }
        // 只在计量区间外读取真正的交换链图像，不用输入纹理替代窗口输出。
        if let Some(pixels) = readback {
            *pixels = gpu
                .read_texture_rgba8(&frame.texture, WIDTH, HEIGHT)
                .unwrap();
        }
        self.app.window.as_ref().unwrap().pre_present_notify();
        let submitted = Instant::now();
        frame.present();
        let end = Instant::now();
        Presentation {
            acquire: wait,
            composite: submitted - acquired,
            present: end - submitted,
            end,
        }
    }
}
