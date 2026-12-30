//! 聚焦和场景保存使用相同的 egui 工作区、GPU 视口与截图路径。
use super::{egui, egui_wgpu, wgpu, EditorApp, GpuContext};
use std::{path::Path, time::Instant};

pub(super) fn frames(
    width: u32,
) -> impl FnMut(&mut EditorApp<'_>, Vec<egui::Event>, Option<&Path>) -> (egui::FullOutput, egui::Rect)
{
    frames_at(width, 720, Instant::now)
}

pub(super) fn frames_at(
    width: u32,
    height: u32,
    now: impl Fn() -> Instant,
) -> impl FnMut(&mut EditorApp<'_>, Vec<egui::Event>, Option<&Path>) -> (egui::FullOutput, egui::Rect)
{
    frames_with_gpu(width, height, now, GpuContext::headless().unwrap())
}

pub(super) fn frames_with_gpu(
    width: u32,
    height: u32,
    now: impl Fn() -> Instant,
    gpu: GpuContext,
) -> impl FnMut(&mut EditorApp<'_>, Vec<egui::Event>, Option<&Path>) -> (egui::FullOutput, egui::Rect)
{
    let ctx = egui::Context::default();
    super::super::install_fonts(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.);

    let mut painter = egui_wgpu::Renderer::new(
        gpu.device(),
        wgpu::TextureFormat::Rgba8Unorm,
        None,
        1,
        false,
    );
    let mut gpu = Some(gpu);
    let mut time = 0.;
    move |app: &mut EditorApp<'_>, events: Vec<egui::Event>, shot: Option<&Path>| {
        for event in &events {
            if let egui::Event::PointerButton {
                pos, pressed: true, ..
            } = event
            {
                assert!(
                    (0.0..height as f32).contains(&pos.y),
                    "点击超出窗口 {pos:?}，高度 {height}"
                );
            }
        }
        // 每组手势前用 Home 复位并隔开双击窗口，避免把跨面板点击合成三击。
        time += if matches!(
            events.first(),
            Some(egui::Event::Key {
                key: egui::Key::Home,
                ..
            })
        ) {
            0.6
        } else {
            0.035
        };
        let mut rect = egui::Rect::NOTHING;
        let play_scene = app.state.play_scene_generation();
        let mut output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width as f32, height as f32),
                )),
                time: Some(time),
                modifiers: events
                    .iter()
                    .rev()
                    .find_map(|event| match event {
                        egui::Event::PointerButton { modifiers, .. }
                        | egui::Event::Key { modifiers, .. } => Some(*modifiers),
                        _ => None,
                    })
                    .unwrap_or_default(),
                events,
                ..Default::default()
            },
            |ctx| {
                app.workspace(ctx, |app, ui| {
                    rect = ui.available_rect_before_wrap();
                    app.ensure_viewport(app.render_size(ui), &mut painter, || gpu.take().unwrap());
                    app.canvas(ui, now(), play_scene).unwrap();
                });
            },
        );
        let context = &app.viewport.as_ref().unwrap().context;
        for (id, delta) in output.textures_delta.set.drain(..) {
            painter.update_texture(context.device(), context.queue(), id, &delta);
        }
        if let Some(path) = shot {
            super::super::write_ui_shot(
                context,
                &ctx,
                &mut painter,
                output.clone(),
                [width, height],
                path,
            )
            .unwrap();
        }
        (output, rect)
    }
}

pub(super) fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

pub(super) fn press(
    width: u32,
    frame: &mut impl FnMut(
        &mut EditorApp<'_>,
        Vec<egui::Event>,
        Option<&Path>,
    ) -> (egui::FullOutput, egui::Rect),
    app: &mut EditorApp<'_>,
    label: &str,
    shot: Option<&Path>,
) {
    frame(app, vec![], None);
    frame(app, vec![], None);
    let (screen, _) = frame(app, vec![], shot);
    let pos = super::text(&screen, label);
    assert!((0.0..width as f32).contains(&pos.x), "{label} 被裁切");
    frame(app, vec![egui::Event::PointerMoved(pos)], None);
    for pressed in [true, false] {
        frame(app, vec![pointer(pos, pressed)], None);
    }
    // 单击要跨过双击时限，仍由真实工作区处理到期动作。
    for _ in 0..12 {
        if app.pending_pick.is_none() {
            break;
        }
        frame(app, vec![], None);
    }
}
