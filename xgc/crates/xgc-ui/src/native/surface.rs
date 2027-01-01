//! 一个桌面共用设备。窗口独占自己的表面、客户区尺寸、控件树与重试截止时间。
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Application, PhysicalSize, Window, WindowEvent, WindowKey};
use crate::WidgetTree;

pub struct Graphics {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
}

impl Graphics {
    pub(super) fn new(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        report: impl Fn(String) + Send + 'static,
    ) -> Result<Self, String> {
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("xgc-editor"),
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor, None))
            .map_err(|err| {
                format!(
                    "Could not create a graphics device on {}. {err}",
                    adapter.get_info().name
                )
            })?;
        // GPU 可能在后台报告故障。只通知一次，正常退出释放设备时不报错。
        let failure = Arc::new(std::sync::Mutex::new(Some(report)));
        let notify = move |message| {
            if let Some(send) = failure.lock().expect("设备错误通知锁").take() {
                send(message);
            }
        };
        let lost = notify.clone();
        device.set_device_lost_callback(move |reason, detail| {
            if matches!(
                reason,
                wgpu::DeviceLostReason::Unknown | wgpu::DeviceLostReason::Destroyed
            ) {
                lost(format!(
                    "Graphics device lost ({reason:?}). Restart the editor. {detail}"
                ));
            }
        });
        device.on_uncaptured_error(Box::new(move |err| {
            notify(format!("Graphics operation failed. {err}"))
        }));
        Ok(Self {
            instance,
            adapter,
            device: Arc::new(device),
            queue: Arc::new(queue),
        })
    }

    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }
    pub fn device(&self) -> &Arc<wgpu::Device> {
        &self.device
    }
    pub fn queue(&self) -> &Arc<wgpu::Queue> {
        &self.queue
    }

    pub(super) fn create_surface(
        &self,
        window: &Arc<Window>,
    ) -> Result<wgpu::Surface<'static>, String> {
        self.instance
            .create_surface(window.clone())
            .map_err(|err| format!("Could not create the window surface. {err}"))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WindowInfo {
    pub size: PhysicalSize<u32>,
    pub scale_factor: f64,
    pub minimized: bool,
    pub occluded: bool,
    pub surface_generation: u64,
    pub presented: u64,
}

impl WindowInfo {
    pub fn drawable(&self) -> bool {
        self.size.width != 0 && self.size.height != 0 && !self.minimized && !self.occluded
    }

    pub fn logical_size(&self) -> super::LogicalSize<f64> {
        self.size.to_logical(self.scale_factor)
    }
}

/// 应用只向本帧的编码器录制命令，提交和呈现由事件循环统一处理。
pub struct Frame<'a> {
    pub key: WindowKey,
    pub info: WindowInfo,
    pub gpu: &'a Graphics,
    pub tree: &'a mut WidgetTree,
    pub target: &'a wgpu::Texture,
    pub encoder: &'a mut wgpu::CommandEncoder,
}

impl Frame<'_> {
    /// 取当前表面的实际尺寸和窗口比例，避免各个调用方重复换算。
    pub fn layout(
        &mut self,
        theme: crate::layout::Theme,
        text: &mut dyn FnMut(&str, f64) -> [f64; 2],
    ) -> Result<crate::layout::LayoutStats, String> {
        self.tree.layout(
            [self.info.size.width, self.info.size.height],
            self.info.scale_factor,
            theme,
            text,
        )
    }
}

fn configure(
    surface: &wgpu::Surface<'_>,
    gpu: &Graphics,
    size: PhysicalSize<u32>,
) -> Result<(), String> {
    let max = gpu.device.limits().max_texture_dimension_2d;
    if size.width > max || size.height > max {
        return Err(format!(
            "Window exceeds the graphics device limit of {max} pixels. Reduce the window size."
        ));
    }
    let caps = surface.get_capabilities(&gpu.adapter);
    let format = caps
        .formats
        .into_iter()
        .find(|format| {
            matches!(
                format,
                wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
            )
        })
        .ok_or("This display does not support an sRGB editor surface.")?;
    if !caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
        return Err("This display does not support synchronized presentation.".into());
    }
    surface.configure(
        &gpu.device,
        &wgpu::SurfaceConfiguration {
            // 仅支持读取的表面允许显式截帧。普通呈现不复制像素。
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | (caps.usages & wgpu::TextureUsages::COPY_SRC),
            format,
            width: size.width,
            height: size.height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
        },
    );
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
enum Recovery {
    Recreate,
    Reconfigure,
    Retry,
}

#[derive(Default)]
struct Retry {
    consecutive: u32,
    deadline: Option<Instant>,
}

impl Retry {
    fn failed(&mut self, now: Instant, error: wgpu::SurfaceError) -> Result<Recovery, String> {
        use wgpu::SurfaceError::*;
        let action = match error {
            Lost => Recovery::Recreate,
            Outdated => Recovery::Reconfigure,
            Timeout => Recovery::Retry,
            OutOfMemory => return Err("The graphics device ran out of memory. Close other graphics applications and restart the editor.".into()),
        };
        // 连续获取失败时逐步延长等待，防止空转或无限重建。
        if self.consecutive >= 6 {
            return Err(format!(
                "Could not present the editor window after repeated retries. {error}"
            ));
        }
        self.deadline = Some(now + Duration::from_millis(16 << self.consecutive));
        self.consecutive += 1;
        Ok(action)
    }
}

pub(super) struct Screen {
    surface: Option<wgpu::Surface<'static>>,
    pub window: Arc<Window>,
    pub info: WindowInfo,
    pub tree: WidgetTree,
    pub device: super::input::Device,
    configured: Option<PhysicalSize<u32>>,
    retry: Retry,
}

impl Screen {
    pub fn new(
        window: Arc<Window>,
        surface: wgpu::Surface<'static>,
        gpu: &Graphics,
    ) -> Result<Self, String> {
        if !gpu.adapter.is_surface_supported(&surface) {
            return Err("The selected graphics device cannot present to this window.".into());
        }
        let info = WindowInfo {
            size: window.inner_size(),
            scale_factor: window.scale_factor(),
            minimized: window.is_minimized().unwrap_or(false),
            occluded: false,
            surface_generation: 1,
            presented: 0,
        };
        Ok(Self {
            surface: Some(surface),
            window,
            info,
            tree: WidgetTree::new(),
            device: Default::default(),
            configured: None,
            retry: Retry::default(),
        })
    }

    pub fn discard_surface(&mut self) {
        self.surface = None;
        self.configured = None;
    }

    pub fn resume(&mut self) {
        self.info.size = self.window.inner_size();
        self.info.scale_factor = self.window.scale_factor();
        self.info.minimized = self.window.is_minimized().unwrap_or(false);
        self.info.occluded = false;
        self.redraw();
    }

    pub fn update(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::Resized(size) => self.info.size = *size,
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.info.scale_factor = *scale_factor;
                self.info.size = self.window.inner_size();
            }
            WindowEvent::Occluded(hidden) => self.info.occluded = *hidden,
            _ => return,
        }
        self.info.minimized = self.window.is_minimized().unwrap_or(false);
        if !self.info.drawable() {
            self.configured = None;
        }
        self.redraw();
    }

    pub fn redraw(&self) {
        if self.info.drawable() && self.retry.deadline.is_none() {
            self.window.request_redraw();
        }
    }

    pub fn retry_deadline(&mut self, now: Instant) -> Option<Instant> {
        let deadline = self.retry.deadline?;
        if !self.info.drawable() {
            return None;
        }
        if now < deadline {
            return Some(deadline);
        }
        self.retry.deadline = None;
        self.redraw();
        None
    }

    fn prepare(&mut self, gpu: &Graphics) -> Result<&wgpu::Surface<'static>, String> {
        if self.surface.is_none() {
            let surface = gpu.create_surface(&self.window)?;
            if !gpu.adapter.is_surface_supported(&surface) {
                return Err("Cannot restore this window on the current graphics device.".into());
            }
            self.surface = Some(surface);
            self.info.surface_generation += 1;
        }
        let surface = self.surface.as_ref().expect("表面已创建");
        if self.configured != Some(self.info.size) {
            configure(surface, gpu, self.info.size)?;
            self.configured = Some(self.info.size);
        }
        Ok(surface)
    }

    pub fn present(
        &mut self,
        key: WindowKey,
        gpu: &Graphics,
        app: &mut impl Application,
    ) -> Result<bool, String> {
        if !self.info.drawable() || self.retry.deadline.is_some() {
            return Ok(false);
        }
        // 系统重绘和尺寸消息可能交错，获取交换链前确认真实客户区。
        self.info.size = self.window.inner_size();
        self.info.minimized = self.window.is_minimized().unwrap_or(false);
        if !self.info.drawable() {
            return Ok(false);
        }
        let frame = match self.prepare(gpu)?.get_current_texture() {
            Ok(frame) => frame,
            Err(error) => {
                match self.retry.failed(Instant::now(), error)? {
                    Recovery::Recreate => self.discard_surface(),
                    Recovery::Reconfigure => self.configured = None,
                    Recovery::Retry => {}
                }
                return Ok(false);
            }
        };
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("xgc-editor-frame"),
            });
        app.draw(Frame {
            key,
            info: self.info,
            gpu,
            tree: &mut self.tree,
            target: &frame.texture,
            encoder: &mut encoder,
        })?;
        gpu.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        if frame.suboptimal {
            self.configured = None;
        }
        frame.present();
        self.info.presented += 1;
        self.retry = Retry::default();
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_extent_or_hidden_never_draws() {
        let mut info = WindowInfo {
            size: PhysicalSize::new(1280, 720),
            scale_factor: 1.25,
            minimized: false,
            occluded: false,
            surface_generation: 1,
            presented: 0,
        };
        assert_eq!(
            info.logical_size(),
            super::super::LogicalSize::new(1024., 576.)
        );
        assert!(info.drawable());
        for (width, height, minimized, occluded) in [
            (0, 0, false, false),
            (0, 720, false, false),
            (1280, 0, false, false),
            (1280, 720, true, false),
            (1280, 720, false, true),
        ] {
            info.size = PhysicalSize::new(width, height);
            info.minimized = minimized;
            info.occluded = occluded;
            assert!(!info.drawable());
        }
    }

    #[test]
    fn retry_is_bounded_and_distinguishes_invalid_surfaces_from_busy_queues() {
        use wgpu::SurfaceError::*;
        let mut retry = Retry::default();
        let now = Instant::now();
        for (attempt, (error, action)) in [
            (Lost, Recovery::Recreate),
            (Outdated, Recovery::Reconfigure),
            (Timeout, Recovery::Retry),
        ]
        .into_iter()
        .cycle()
        .take(6)
        .enumerate()
        {
            assert_eq!(retry.failed(now, error).unwrap(), action);
            assert_eq!(
                retry.deadline,
                Some(now + Duration::from_millis(16 << attempt))
            );
        }
        assert!(retry.failed(now, Lost).unwrap_err().contains("retries"));
        let mut oom = Retry::default();
        assert!(oom.failed(now, OutOfMemory).unwrap_err().contains("memory"));
        assert!(oom.deadline.is_none());
    }
}
