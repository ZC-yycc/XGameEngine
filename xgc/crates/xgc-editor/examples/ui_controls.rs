//! UI10 只读验收。全部图元来自通用控件，角色、列宽和选中项来自本窗保留树。
#[path = "ui_controls/scenario.rs"]
mod scenario;
#[path = "ui_controls/scene.rs"]
mod scene;
#[path = "ui_controls/screen.rs"]
mod screen;
use screen::Screen;
use std::path::PathBuf;
use xgc_editor::native::{
    capture,
    fonts::{install, Sources},
};
use xgc_render::GpuContext;
use xgc_ui::{
    draw::Painter,
    text::Fonts,
    visual::{ControlPainter, Look},
};

struct Review<'a> {
    gpu: GpuContext,
    painter: Painter,
    controls: ControlPainter<'a>,
    fonts: &'a Fonts,
}
impl Review<'_> {
    fn frame(&mut self, s: &mut Screen, state: &str) -> Result<(), String> {
        s.sync(self.fonts)?;
        let styles = s.styles();
        let cols = s.table.widths();
        let list = self.controls.draw(
            &mut s.t,
            &self.painter,
            self.gpu.device(),
            self.gpu.queue(),
            |id| Look {
                columns: cols,
                ..styles.get(&id).copied().unwrap_or_default()
            },
        )?;
        let (rgba, stats) = capture(&self.gpu, &mut self.painter, &list)?;
        let stem = format!("controls-{}-{state}", s.size[0]);
        println!(
            "{stem} selected={:?} tree={} table={} vertices={} batches={}",
            s.selected,
            s.outline.list().keys().len(),
            s.table.list.keys().len(),
            stats.vertices,
            stats.batches
        );
        if let Some(dir) = std::env::var_os("XGC_WINDOWS_OUTPUT") {
            std::fs::write(PathBuf::from(dir).join(format!("{stem}.rgba")), rgba)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
fn main() -> Result<(), String> {
    let gpu = GpuContext::headless().map_err(|e| e.to_string())?;
    println!(
        "adapter={} backend={:?}",
        gpu.adapter_info().name,
        gpu.adapter_info().backend
    );
    let painter = Painter::new(gpu.device());
    let fonts = install(Sources::Bundled)?;
    let mut review = Review {
        gpu,
        painter,
        fonts: &fonts,
        controls: ControlPainter::new(&fonts),
    };
    for (size, scale) in [([1280, 720], 1.), ([1440, 900], 1.25), ([1920, 1080], 1.5)] {
        scenario::run(&mut review, size, scale)?;
    }
    assert_eq!(fonts.system_queries(), 0);
    Ok(())
}
