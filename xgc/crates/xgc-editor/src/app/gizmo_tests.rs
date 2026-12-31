//! 真实 egui 指针事件驱动的视口 Gizmo 回归。
//!
//! 旧实现把 `Response::drag_delta()` 当成整次拖动的累计位移，每帧都从 `start` 重算；
//! egui 0.30 的 `drag_delta()` 是单帧增量，所以真实鼠标连续拖动时松手只剩最后一帧的
//! 小位移，再经吸附后几乎弹回原位。这里用真实 `RawInput` 指针事件驱动 `paint_gizmo`：
//! 先小步移动再松手，断言最终位置等于全程累计位移，而不是最后一小步。

use super::*;
use crate::gizmo::project;
use xgc_render::camera_view_projection;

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
#[ignore = "需要真实 wgpu 设备，串行验证工作区面板和视口拾取"]
fn workspace_click_selects_mesh_and_clears_on_background() {
    let mut app = EditorApp::new(EditorState::demo(), Default::default());
    let hash = app.state.world().state_hash();
    let target = app.state.entities()[1].id;
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let gpu = GpuContext::headless().unwrap();
    let mut painter = egui_wgpu::Renderer::new(
        gpu.device(),
        wgpu::TextureFormat::Rgba8Unorm,
        None,
        1,
        false,
    );
    let mut context = Some(gpu);
    let mut frame = |app: &mut EditorApp<'_>, events| {
        let mut rect = egui::Rect::NOTHING;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 720.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.workspace(ctx, |app, ui| {
                    rect = ui.available_rect_before_wrap();
                    app.ensure_viewport(app.render_size(ui), &mut painter, || {
                        context.take().unwrap()
                    });
                    app.canvas(ui, Instant::now(), None).unwrap();
                });
            },
        );
        rect
    };
    let rect = frame(&mut app, vec![]);
    assert!(rect.height() > 500. && rect.width() > 650.);
    for (pos, expected) in [
        (rect.center(), Some(target)),
        (rect.min + egui::Vec2::splat(15.), None),
    ] {
        for pressed in [true, false] {
            frame(
                &mut app,
                if pressed {
                    vec![egui::Event::PointerMoved(pos), pointer_button(pos, true)]
                } else {
                    // 同帧松开后指针落到相反目标。选择和清空都必须按松键坐标。
                    let after = if expected.is_some() {
                        rect.min + egui::Vec2::splat(15.)
                    } else {
                        rect.center()
                    };
                    vec![pointer_button(pos, false), egui::Event::PointerMoved(after)]
                },
            );
        }
        assert_eq!(app.state.selected(), expected);
        frame(&mut app, vec![]);
        assert_eq!(app.last_selection, expected);
    }
    assert_eq!(app.state.world().state_hash(), hash);
    assert!(!app.state.is_dirty());
}

#[test]
fn secondary_drag_over_handle_never_edits_an_object() {
    let mut app = EditorApp::new(EditorState::demo(), Default::default());
    let id = app.state.entities()[1].id;
    app.state.select(Some(id));
    let hash = app.state.world().state_hash();
    let ctx = egui::Context::default();
    let mut rect = None;
    let pos = egui::pos2(442.0, 225.0);
    run_frame(&ctx, &mut app, vec![], &mut rect);
    run_frame(
        &ctx,
        &mut app,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        &mut rect,
    );
    for delta in [5.0, 10.0, 20.0, 40.0] {
        run_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(pos + egui::vec2(delta, 0.0))],
            &mut rect,
        );
    }
    assert_eq!(app.state.world().state_hash(), hash);
    assert!(!app.state.can_undo());
    assert!(!app.state.is_dirty());
}

#[test]
fn real_pointer_drag_accumulates_whole_gesture() {
    check_drag([0.; 3], false);
    check_drag([0., 0., 4.5], false); // 离相机仅半米，手柄已缩短，位移仍要跟随指针。
}

#[test]
fn snapping_a_translation_preserves_the_other_two_coordinates() {
    check_drag([0.2, 0.4, 0.13], true);
}

fn check_drag(start: [f32; 3], snapping: bool) {
    let mut app = EditorApp::new(EditorState::demo(), Default::default());
    app.tools.snap = snapping;
    drag_translation(app, start);
}

pub(super) fn drag_translation(mut app: EditorApp<'_>, start: [f32; 3]) -> [f32; 3] {
    let id = app.state.entities()[1].id;
    app.state.set_entity_position(id, start).unwrap();
    app.state.select(Some(id));
    app.gizmo_mode = GizmoMode::Translate;

    let ctx = egui::Context::default();
    let mut rect = None;
    run_frame(&ctx, &mut app, Vec::new(), &mut rect);
    let rect = rect.expect("CentralPanel 应给出可用区域");
    let size = [rect.width(), rect.height()];
    let mvp = camera_view_projection(app.state.world(), SCREEN[0] as u32, SCREEN[1] as u32)
        .expect("demo 场景应有相机");
    let [x, y, z] = start;
    let origin = rect.min + egui::Vec2::from(project(mvp, start, size).unwrap());
    let unit = rect.min + egui::Vec2::from(project(mvp, [x + 1., y, z], size).unwrap());
    let direction = (unit - origin).normalized();
    let pixels_per_unit = (unit - origin).length();
    let end = origin + direction * pixels_per_unit.min(70.);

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
    let mut expected = x + total_pixels / pixels_per_unit;
    if app.tools.snap {
        expected = crate::snap(expected, app.tools.grid);
    }
    assert!(
        (position[0] - expected).abs() < 0.001,
        "真实拖动应走完累计位移：期望 x≈{expected:.3}，实际 {position:?}（每帧增量不应覆盖整次拖动）"
    );
    assert_eq!(&position[1..], &start[1..], "X 轴拖动不应吸附 Y 和 Z");
    position
}
fn run_handle_drag(app: &mut EditorApp<'_>, start: egui::Pos2, cancel: bool) {
    let ctx = egui::Context::default();
    let mut frame = |events| run_frame(&ctx, app, events, &mut None);
    frame(vec![]);
    frame(vec![
        egui::Event::PointerMoved(start),
        pointer_button(start, true),
    ]);
    let end = start + egui::vec2(60., 0.);
    frame(vec![egui::Event::PointerMoved(end)]);
    if cancel {
        frame(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    frame(vec![pointer_button(end, false)]);
}

#[test]
fn handle_drag_esc_keeps_the_original_revision_and_redo_branch() {
    let mut app = EditorApp::new(EditorState::demo(), Default::default());
    let id = app.state.entities()[1].id;
    app.state.set_entity_position(id, [4., 2., 1.]).unwrap();
    assert!(app.state.undo().unwrap());
    app.state.select(Some(id));
    let before = app.state.world().world_data();
    run_handle_drag(&mut app, egui::pos2(442., 225.), true);
    assert_eq!(app.state.entity_position(id), Some([0.; 3]));
    assert_eq!(app.state.world().world_data(), before);
    assert!(!app.state.is_dirty());
    assert!(app.state.redo().unwrap());
    assert_eq!(app.state.entity_position(id), Some([4., 2., 1.]));
}

#[test]
fn handle_drag_center_scales_all_axes_proportionally_in_one_edit() {
    let mut app = EditorApp::new(EditorState::demo(), Default::default());
    let id = app.state.entities()[1].id;
    app.state.set_entity_scale(id, [1., 2., 3.]).unwrap();
    app.state.select(Some(id));
    app.gizmo_mode = GizmoMode::Scale;
    run_handle_drag(&mut app, egui::pos2(400., 225.), false);
    let [x, y, z] = app.state.entity_scale(id).unwrap();
    assert!(x > 1. && y == x * 2. && z == x * 3., "scale {x} {y} {z}");
    assert!(app.state.undo().unwrap());
    assert_eq!(app.state.entity_scale(id), Some([1., 2., 3.]));
    assert!(app.state.redo().unwrap());
    assert_eq!(app.state.entity_scale(id), Some([x, y, z]));
}

#[test]
fn release_cannot_overwrite_another_history_branch_with_the_same_revision() {
    let mut app = EditorApp::new(EditorState::demo(), Default::default());
    let id = app.state.entities()[1].id;
    app.state.select(Some(id));
    app.state.set_entity_scale(id, [4.; 3]).unwrap();
    let revision = app.state.world().revision();

    let ctx = egui::Context::default();
    let start = egui::pos2(442., 225.);
    let end = start + egui::vec2(60., 0.);
    run_frame(&ctx, &mut app, vec![], &mut None);
    run_frame(
        &ctx,
        &mut app,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
        &mut None,
    );
    run_frame(
        &ctx,
        &mut app,
        vec![egui::Event::PointerMoved(end)],
        &mut None,
    );
    assert!(app.gizmo.is_some());
    let shown = crate::gizmo::scene_world(&app.state, app.gizmo.as_ref());
    assert_ne!(shown.state_hash(), app.state.world().state_hash());

    assert!(app.state.undo().unwrap());
    app.state.set_entity_scale(id, [3.; 3]).unwrap();
    assert_eq!(app.state.selected(), Some(id));
    assert_eq!(app.state.world().revision(), revision);
    let edited = app.state.world().world_data();
    let shown = crate::gizmo::scene_world(&app.state, app.gizmo.as_ref());
    assert_eq!(shown.world_data(), edited);
    run_frame(&ctx, &mut app, vec![pointer_button(end, false)], &mut None);
    assert!(app.gizmo.is_none());
    assert_eq!(app.state.entity_scale(id), Some([3.; 3]));
    assert_eq!(app.state.world().world_data(), edited);
    assert!(app.state.undo().unwrap());
    assert!(!app.state.can_undo());
}

#[test]
fn transform_ends_at_the_button_up_position_even_with_later_motion() {
    let drag = |tail: bool| {
        let mut app = EditorApp::new(EditorState::demo(), Default::default());
        let id = app.state.entities()[1].id;
        app.state.select(Some(id));
        app.tools.snap = false;
        app.gizmo_mode = GizmoMode::Scale;
        let ctx = egui::Context::default();
        let start = egui::pos2(SCREEN[0] * 0.5, SCREEN[1] * 0.5);
        let mut frame = |events| run_frame(&ctx, &mut app, events, &mut None);
        frame(vec![]);
        frame(vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ]);
        frame(vec![egui::Event::PointerMoved(start + egui::vec2(16., 0.))]);
        let mut events = vec![pointer_button(start + egui::vec2(40., 0.), false)];
        if tail {
            events.push(egui::Event::PointerMoved(start - egui::vec2(20., 0.)));
        }
        frame(events);
        assert!(app.gizmo.is_none());
        let result = app.state.entity_scale(id).unwrap();
        assert!(app.state.undo().unwrap());
        assert!(!app.state.can_undo());
        let original = app.state.entity_scale(id).unwrap();
        assert_eq!(result, original.map(|v| v * 1.5));
        result
    };
    assert_eq!(drag(false), drag(true));
}
