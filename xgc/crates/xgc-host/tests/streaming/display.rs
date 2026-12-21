//! 只给显式选择的 S5 窗口测量建立交换链。视口渲染仍由同一条 ScriptedRunner → Renderer 路径完成。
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

use super::{timings::COMPOSE, HEIGHT, WIDTH};

const SIZE: PhysicalSize<u32> = PhysicalSize::new(WIDTH, HEIGHT);

#[derive(Default)]
struct App {
    window: Option<Arc<Window>>,
    unavailable: bool,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.window.get_or_insert_with(|| {
            let attr = Window::default_attributes()
                .with_title("XGC S5")
                .with_active(false)
                .with_inner_size(SIZE)
                .with_resizable(false);
            Arc::new(events.create_window(attr).expect("无法打开 S5 窗口"))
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
    events: EventLoop<()>,
    app: App,
    painter: Renderer,
    ui: egui::Context,
    image: Option<egui::TextureId>,
}

pub(super) struct Presentation {
    pub acquire: Duration,
    pub composite: Duration,
    pub present: Duration,
    pub end: Instant,
}

impl Display {
    pub(super) fn open() -> (Self, GpuContext) {
        let mut events = EventLoop::builder().with_any_thread(true).build().unwrap();
        let mut app = App::default();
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
        .expect("S5 需要支持交换链的 GPU");
        let mut config = surface.get_default_config(&adapter, WIDTH, HEIGHT).unwrap();
        let caps = surface.get_capabilities(&adapter);
        config.format = egui_wgpu::preferred_framebuffer_format(&caps.formats).unwrap();
        config.present_mode = wgpu::PresentMode::Fifo;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("xgc-s5-surface"),
                required_features: wgpu::Features::TIMESTAMP_QUERY,
                ..Default::default()
            },
            None,
        ))
        .expect("S5 窗口测量要求设备时间戳");
        surface.configure(&device, &config);
        let painter = Renderer::new(&device, config.format, None, 1, true);
        let gpu = GpuContext::from_arc(
            Arc::new(device),
            Arc::new(queue),
            adapter.get_info(),
            xgc_render::preferred_sample_count(&adapter),
        );
        println!(
            "S5 window={WIDTH}x{HEIGHT} surface={:?} present_mode={:?}",
            config.format, config.present_mode
        );
        let display = Self {
            surface,
            events,
            app,
            painter,
            ui: egui::Context::default(),
            image: None,
        };
        (display, gpu)
    }

    pub(super) fn pump(&mut self) {
        let status = self
            .events
            .pump_app_events(Some(Duration::ZERO), &mut self.app);
        assert!(matches!(status, PumpStatus::Continue), "测试窗口关闭");
        let window = self.app.window.as_ref().unwrap();
        assert_eq!(window.inner_size(), SIZE, "客户区改变");
        assert!(
            !self.app.unavailable && window.is_minimized() != Some(true),
            "窗口不可见"
        );
    }

    pub(super) fn present(&mut self, gpu: &GpuContext, scene: &wgpu::Texture) -> Presentation {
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
        let start = Instant::now();
        let frame = self
            .surface
            .get_current_texture()
            .expect("获取交换链图像失败");
        let acquired = Instant::now();
        let view = frame.texture.create_view(&Default::default());
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(COMPOSE),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: gpu.pass_timestamps(COMPOSE),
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
        self.app.window.as_ref().unwrap().pre_present_notify();
        let submitted = Instant::now();
        frame.present();
        let end = Instant::now();
        Presentation {
            acquire: acquired - start,
            composite: submitted - acquired,
            present: end - submitted,
            end,
        }
    }
}
