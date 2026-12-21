//! 真实 egui 指针事件驱动的视口 Gizmo 回归。
//!
//! 旧实现把 `Response::drag_delta()` 当成整次拖动的累计位移，每帧都从 `start` 重算；
//! egui 0.30 的 `drag_delta()` 是单帧增量，所以真实鼠标连续拖动时松手只剩最后一帧的
//! 小位移，再经吸附后几乎弹回原位。这里用真实 `RawInput` 指针事件驱动 `paint_gizmo`：
//! 先小步移动再松手，断言最终位置等于全程累计位移，而不是最后一小步。

use super::*;
use crate::gizmo::project;

const SCREEN: [f32; 2] = [800.0, 450.0];

/// 复刻视口里的交互面：铺满 CentralPanel、Sense::click_and_drag，再调用 `paint_gizmo`。
fn run_frame(
    ctx: &egui::Context,
    app: &mut EditorApp<'_>,
    events: Vec<egui::Event>,
    rect_out: &mut Option<egui::Rect>,
) {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SCREEN[0], SCREEN[1]));
    let input = egui::RawInput {
        screen_rect: Some(screen),
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                *rect_out = Some(rect);
                let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                let painter = ui.painter_at(rect);
                app.paint_gizmo(
                    &painter,
                    rect,
                    &response,
                    [SCREEN[0] as u32, SCREEN[1] as u32],
                );
            });
    });
}

fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

#[test]
fn real_pointer_drag_accumulates_whole_gesture() {
    let mut app = EditorApp::new(EditorState::demo(), Default::default());
    let id = app.state.entities()[1].id;
    app.state.select(Some(id));
    app.snap = false;
    app.gizmo_mode = GizmoMode::Translate;

    let ctx = egui::Context::default();
    let mut rect = None;
    run_frame(&ctx, &mut app, Vec::new(), &mut rect);
    let rect = rect.expect("CentralPanel 应给出可用区域");
    let size = [rect.width(), rect.height()];
    let mvp = camera_view_projection(app.state.world(), SCREEN[0] as u32, SCREEN[1] as u32)
        .expect("demo 场景应有相机");
    let origin = project(mvp, [0.0, 0.0, 0.0], size).expect("原点应在视锥内") + rect.min.to_vec2();
    let end = project(mvp, [1.0, 0.0, 0.0], size).expect("X 轴端点应在视锥内") + rect.min.to_vec2();
    let direction = (end - origin).normalized();
    let pixels_per_unit = (end - origin).length().max(1.0);

    // 按下：指针停在 X 轴手柄上。
    let mut rect_slot = Some(rect);
    run_frame(
        &ctx,
        &mut app,
        vec![egui::Event::PointerMoved(end)],
        &mut rect_slot,
    );
    run_frame(
        &ctx,
        &mut app,
        vec![pointer_button(end, true)],
        &mut rect_slot,
    );
    // 连续 6 帧、每帧 10px：真实鼠标拖动被拆成多个单帧增量。
    let total_pixels = 60.0_f32;
    let mut pos = end;
    for _ in 0..6 {
        pos += direction * (total_pixels / 6.0);
        run_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(pos)],
            &mut rect_slot,
        );
    }
    run_frame(
        &ctx,
        &mut app,
        vec![pointer_button(pos, false)],
        &mut rect_slot,
    );

    let position = app.state.entity_position(id).expect("demo 实体应可读位置");
    let expected = total_pixels / pixels_per_unit;
    assert!(
        (position[0] - expected).abs() < 0.05,
        "真实拖动应走完累计位移：期望 x≈{expected:.3}，实际 {position:?}（每帧增量不应覆盖整次拖动）"
    );
    assert!(position[1].abs() < 1e-4 && position[2].abs() < 1e-4);
}
