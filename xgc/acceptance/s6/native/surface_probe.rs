//! 只用于 S6 隔离构建。核验根窗口和原生产图元，原样交给 Painter。
#![allow(missing_docs)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui_wgpu::winit::XgcSurfaceSample;
use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};

use crate::{egui, epaint, wgpu};

const CLIENT: [u32; 2] = [1280, 720];

#[derive(Clone, Copy, Debug)]
pub struct WindowFrame {
    pub hwnd: isize,
    pub client: [u32; 2],
    pub scale: f64,
    pub pixels_per_point: f32,
    pub meshes: usize,
    pub viewport_rect: [f32; 4],
    pub viewport_indices: usize,
    pub update_wall: Duration,
    pub tessellate_wall: Duration,
    pub surface: XgcSurfaceSample,
    pub painter_wall: Duration,
    pub returned: std::time::Instant,
}

pub type Receipt = Arc<Mutex<Option<WindowFrame>>>;

#[derive(Clone)]
pub(crate) struct Request {
    index: u32,
    queries: Option<Arc<wgpu::QuerySet>>,
    texture: egui::TextureId,
    result: Receipt,
}

fn key() -> egui::Id {
    egui::Id::new("xgc_s6_native_measurement")
}

pub fn request(
    ctx: &egui::Context,
    index: u32,
    queries: Option<Arc<wgpu::QuerySet>>,
    texture: egui::TextureId,
) -> Receipt {
    let result = Receipt::default();
    ctx.data_mut(|data| {
        assert!(data.get_temp::<Request>(key()).is_none());
        data.insert_temp(
            key(),
            Request {
                index,
                queries,
                texture,
                result: result.clone(),
            },
        );
    });
    result
}

pub(crate) fn take(ctx: &egui::Context) -> Option<Request> {
    ctx.data_mut(|data| {
        let request = data.get_temp::<Request>(key());
        data.remove::<Request>(key());
        request
    })
}

pub(crate) struct PendingFrame {
    request: Request,
    hwnd: isize,
    scale: f64,
    pixels_per_point: f32,
    meshes: usize,
    viewport_rect: [f32; 4],
    viewport_indices: usize,
    update_wall: Duration,
    tessellate_wall: Duration,
}

impl Request {
    pub(crate) fn prepare(
        self,
        window: &winit::window::Window,
        pixels_per_point: f32,
        primitives: &[epaint::ClippedPrimitive],
        update_wall: Duration,
        tessellate_wall: Duration,
    ) -> PendingFrame {
        let handle = window.window_handle().expect("原生窗口句柄").as_raw();
        let RawWindowHandle::Win32(handle) = handle else {
            panic!("S6 需要 Win32 HWND：{handle:?}");
        };
        let client = window.inner_size();
        let scale = window.scale_factor();
        assert_eq!([client.width, client.height], CLIENT);
        assert_eq!(scale, 1.0, "1280×720 S6 需要原生 DPI 100%");
        assert_eq!(pixels_per_point, 1.0);
        assert_eq!(window.is_visible(), Some(true));
        assert_eq!(window.is_minimized(), Some(false));

        // 生产视口纹理必须进入当前实际提交的列表，且裁剪后有面积。
        let mut viewport = None;
        let mut meshes = 0;
        let full = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
        for primitive in primitives {
            let epaint::Primitive::Mesh(mesh) = &primitive.primitive else {
                panic!("S6 工况出现额外 paint callback，须重新核对合成负载");
            };
            if mesh.indices.is_empty() || !primitive.clip_rect.intersect(full).is_positive() {
                continue;
            }
            meshes += 1;
            if mesh.texture_id == self.texture {
                let rect = mesh
                    .calc_bounds()
                    .intersect(primitive.clip_rect)
                    .intersect(full);
                assert!(rect.width() >= 1.0 && rect.height() >= 1.0);
                assert!(viewport.replace((rect, mesh.indices.len())).is_none());
            }
        }
        let (rect, viewport_indices) = viewport.expect("合成列表缺少可见的 800×450 视口纹理");
        assert!(meshes > 1, "合成列表缺少编辑器面板");
        assert_eq!(viewport_indices, 6);
        PendingFrame {
            request: self,
            hwnd: handle.hwnd.get(),
            scale,
            pixels_per_point,
            meshes,
            viewport_rect: [rect.min.x, rect.min.y, rect.max.x, rect.max.y],
            viewport_indices,
            update_wall,
            tessellate_wall,
        }
    }
}

impl PendingFrame {
    pub(crate) fn timestamp_writes(&self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        Some(wgpu::RenderPassTimestampWrites {
            query_set: self.request.queries.as_deref()?,
            beginning_of_pass_write_index: Some(self.request.index * 2),
            end_of_pass_write_index: Some(self.request.index * 2 + 1),
        })
    }

    pub(crate) fn finish(self, surface: XgcSurfaceSample, painter_wall: Duration) {
        assert_eq!(surface.extent, CLIENT, "获取的交换链纹理尺寸与 HWND 不同");
        assert_eq!(surface.sample_count, 1);
        let report = WindowFrame {
            hwnd: self.hwnd,
            client: CLIENT,
            scale: self.scale,
            pixels_per_point: self.pixels_per_point,
            meshes: self.meshes,
            viewport_rect: self.viewport_rect,
            viewport_indices: self.viewport_indices,
            update_wall: self.update_wall,
            tessellate_wall: self.tessellate_wall,
            surface,
            painter_wall,
            returned: std::time::Instant::now(),
        };
        assert!(self
            .request
            .result
            .lock()
            .unwrap()
            .replace(report)
            .is_none());
    }
}

// 点击位置来自已裁剪的生产图元。只给本进程根窗口投递消息，
// 不占用桌面指针，不向系统输入队列或其他进程发送按键。
pub fn arm(ctx: &egui::Context, label: String) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("s6_input"), label));
}

pub fn target(ctx: &egui::Context) -> egui::Pos2 {
    let xy = ctx
        .data(|d| d.get_temp::<isize>(egui::Id::new("s6_pointer_down")))
        .unwrap();
    egui::pos2((xy & 0xffff) as f32, (xy >> 16) as f32)
}

#[allow(unsafe_code)]
pub(crate) fn dispatch(
    ctx: &egui::Context,
    window: &winit::window::Window,
    shapes: &[epaint::ClippedShape],
) {
    let key = egui::Id::new("s6_input");
    let Some(label) = ctx.data_mut(|d| d.remove_temp::<String>(key)) else {
        return;
    };
    assert_eq!(ctx.viewport_id(), egui::ViewportId::ROOT);
    let handle = window.window_handle().unwrap();
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        panic!("需要 Win32 根窗口");
    };
    #[link(name = "user32")]
    extern "system" {
        fn PostMessageW(hwnd: isize, message: u32, wparam: usize, lparam: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    }
    let hwnd = handle.hwnd.get();
    let mut pid = 0u32;
    // SAFETY: 窗口借用覆盖所有调用，pid 是可写局部值。消息只携带整数。
    assert_ne!(unsafe { GetWindowThreadProcessId(hwnd, &mut pid) }, 0);
    assert_eq!(pid, std::process::id());
    let send = |msg, w, l| assert_ne!(unsafe { PostMessageW(hwnd, msg, w, l) }, 0);
    if label == "type" {
        // VK_END 移到行末。TranslateMessage 会把 WM_CHAR 追加到队尾，
        // 提前投递 X 的抬起会令 winit 在收到字符前就结束这一按键。
        send(0x100, 0x23, 0x014f0001);
        send(0x101, 0x23, 0xc14f0001);
        send(0x100, 0x58, 0x002d0001);
        return;
    }
    if label == "release" {
        send(0x101, 0x58, 0xc02d0001);
        return;
    }
    let press = egui::Id::new("s6_pointer_down");
    if label == "hover" {
        let xy = ctx.data(|d| d.get_temp::<isize>(press)).unwrap();
        send(0x200, 0, xy);
        return;
    }
    if label == "click" {
        let xy = ctx
            .data_mut(|d| d.remove_temp::<isize>(press))
            .expect("缺少点击位置");
        send(0x200, 0, xy);
        send(0x201, 1, xy);
        send(0x202, 0, xy);
        return;
    }
    let pos = shapes
        .iter()
        .find_map(|s| {
            let epaint::Shape::Text(t) = &s.shape else {
                return None;
            };
            let p = t.pos + t.galley.size() * 0.5;
            (t.galley.text() == label && s.clip_rect.contains(p)).then_some(p)
        })
        .unwrap_or_else(|| panic!("找不到控件 {label}"));
    let [x, y] = [pos.x.round() as isize, pos.y.round() as isize];
    assert!((0..1280).contains(&x) && (0..720).contains(&y));
    let xy = x | (y << 16);
    ctx.data_mut(|d| d.insert_temp(press, xy));
    send(0x200, 0, xy);
}
