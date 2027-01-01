//! S1 与 S5 显式选择实窗测量时共用一条交换链合成路径。
//! 场景和窗口尺寸相同，直接逐像素合成。保留获取、提交、呈现的计时边界。

use std::sync::Arc;
use std::time::{Duration, Instant};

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
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    view_format: wgpu::TextureFormat,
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
        // 保持原来优先选择的线性交换链格式。用对应的 sRGB 视图编码一次。
        use wgpu::TextureFormat::{Bgra8Unorm, Rgba8Unorm};
        config.format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, Bgra8Unorm | Rgba8Unorm))
            .unwrap_or(config.format);
        let view_format = config.format.add_srgb_suffix();
        assert!(view_format.is_srgb(), "实窗测试需要 sRGB 输出视图");
        if view_format != config.format {
            config.view_formats.push(view_format);
        }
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
        let pipeline = display_pipeline(&device, view_format);
        let layout = pipeline.get_bind_group_layout(0);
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
            pipeline,
            layout,
            view_format,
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
        assert_eq!(scene.format(), wgpu::TextureFormat::Rgba8UnormSrgb);
        let source = scene.create_view(&Default::default());
        let scene_binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(self.compose_label),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&source),
            }],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let Acquired { frame, wait } = ready.unwrap_or_else(|| self.acquire());
        let acquired = Instant::now();
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.view_format),
            ..Default::default()
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &scene_binding, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue().submit([encoder.finish()]);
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

/// 取当前片元对应的源像素。纹理读取解码 sRGB，目标视图编码 sRGB。
/// 不经过几何缩放、滤波或 CPU 回读，S1 和 S5 共用同一次绘制。
fn display_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("xgc-window-blit"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
@group(0) @binding(0) var scene: texture_2d<f32>;

@vertex
fn vertex(@builtin(vertex_index) id: u32) -> @builtin(position) vec4f {
    let x = f32((id << 1u) & 2u);
    let y = f32(id & 2u);
    return vec4f(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fragment(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return textureLoad(scene, vec2i(pixel.xy), 0);
}
"#
            .into(),
        ),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("xgc-window-blit"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}
