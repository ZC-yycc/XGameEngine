//! 连接现有选卡与场景渲染。UI 仅接收设备资源，无需引用引擎的渲染或世界模块。
pub mod desktop;
pub mod fonts;
mod viewport;
pub use viewport::{capture, viewport_renderer, Viewport};

use std::sync::Arc;
use xgc_render::GpuContext;
use xgc_ui::native::{self, Application, Graphics, Selection, Window};

fn select(window: Arc<Window>) -> Result<Selection, String> {
    let (instance, adapter, surface) =
        GpuContext::request_adapter(|instance| instance.create_surface(window.clone()).map(Some))
            .map_err(|_| "No compatible graphics adapter found. Check the display driver.")?;
    Ok((
        instance,
        adapter,
        surface.ok_or("Could not create the editor surface.")?,
    ))
}

pub fn run(app: &mut impl Application) -> Result<(), String> {
    native::run(app, select)
}

/// 在第一个窗口建立后调用一次。所有后续视口和浮窗沿用同一上下文。
pub fn scene_gpu(gpu: &Graphics) -> GpuContext {
    GpuContext::from_arc(
        gpu.device().clone(),
        gpu.queue().clone(),
        gpu.adapter().get_info(),
        xgc_render::preferred_sample_count(gpu.adapter()),
    )
}
