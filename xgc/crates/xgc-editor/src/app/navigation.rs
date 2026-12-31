//! 采集视口输入，交给独立的场景机位和拾取逻辑。
use super::{clicks, EditorApp};
use crate::scene_view::picking::SceneRay;
use eframe::egui::{self, PointerButton};

mod views;

impl EditorApp<'_> {
    pub(super) fn focus_selection(&mut self) {
        self.orbit.focus_selection(&self.state);
    }

    pub(super) fn navigate(&mut self, response: &egui::Response, size: [u32; 2]) {
        let rect = response.rect;
        let delta = response.drag_delta();
        if response.dragged_by(PointerButton::Secondary) {
            self.orbit
                .turn(delta.into(), self.tools.orbit_speed, self.tools.invert_y);
        } else if response.dragged_by(PointerButton::Middle) {
            self.orbit
                .pan((delta * self.tools.pan_speed).into(), rect.height());
        } else if response.hovered() {
            let scroll = response.ctx.input(|i| i.raw_scroll_delta.y);
            if scroll != 0. {
                self.orbit.zoom(scroll, self.tools.zoom_speed);
            }
        }
        if self.placement.is_none() && response.clicked() {
            let ray = response.ctx.input(clicks::release).and_then(|pos| {
                SceneRay::new(
                    &self.orbit,
                    size,
                    rect.min.into(),
                    rect.size().into(),
                    pos.into(),
                )
            });
            if let (Some(ray), Some(viewport)) = (ray, &mut self.viewport) {
                match ray.select(&mut self.state, &mut viewport.renderer, &self.tree.flags) {
                    Ok(id) => {
                        if id.is_some() {
                            self.object_query.clear();
                        }
                        if clicks::twice(response, id) {
                            self.focus_selection();
                        }
                    }
                    Err(e) => self.status = Some(format!("Picking failed. {e}")),
                }
            }
        }
        if response.dragged()
            || response.hovered() && response.ctx.input(|i| i.raw_scroll_delta.y != 0.)
            || response.clicked()
        {
            response.ctx.request_repaint();
        }
    }
}

#[test]
fn orbit_zoom_and_focus_leave_the_camera_and_history_intact() {
    let mut app = EditorApp::new(crate::EditorState::demo(), Default::default());
    let hash = app.state.world().state_hash();
    app.state.select(Some(app.state.entities()[1].id));
    let before = app.orbit.view([800, 450]);
    assert_eq!(before.1, [0., 0., 5.]);
    app.orbit.pose.yaw = std::f32::consts::FRAC_PI_2;
    let (_, eye) = app.orbit.view([800, 450]);
    assert!((eye[0] - 5.).abs() < 0.0001 && eye[2].abs() < 0.0001);
    app.orbit.pan([30., 10.], 450.);
    assert_ne!(app.orbit.pose.center, [0.; 3]);
    app.focus_selection();
    let mut renderer = xgc_render::Renderer::new(app.viewport_meshes());
    app.orbit
        .apply_focus(&app.state, &mut renderer, [800, 450], || {
            app.tree.rows_for(&app.state)
        })
        .unwrap();
    assert_eq!(app.orbit.pose.center, [0.; 3]);
    let ctx = egui::Context::default();
    let radius = app.orbit.pose.radius;
    for events in [
        vec![],
        vec![
            egui::Event::PointerMoved(egui::pos2(100., 100.)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., 120.),
                modifiers: egui::Modifiers::NONE,
            },
        ],
    ] {
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let res = ui.allocate_rect(
                        ui.available_rect_before_wrap(),
                        egui::Sense::click_and_drag(),
                    );
                    app.navigate(&res, [800, 450]);
                });
            },
        );
    }
    assert!(app.orbit.pose.radius < radius);
    assert_eq!(app.state.world().state_hash(), hash);
    assert!(!app.state.can_undo() && !app.state.is_dirty());
}

#[test]
fn personal_tools_apply_navigation_speed_and_direction_to_real_pointer_events() {
    use egui::{pos2, vec2, Event};
    let measure = |button, speed, invert| {
        let mut app = EditorApp::new(crate::EditorState::demo(), Default::default());
        let world = app.state.world().world_data();
        app.tools.orbit_speed = speed;
        app.tools.pan_speed = speed;
        app.tools.zoom_speed = speed;
        app.tools.invert_y = invert;
        let ctx = egui::Context::default();
        let start = pos2(200., 100.);
        let drag = match button {
            Some(button) => vec![Event::PointerButton {
                pos: start,
                button,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            None => vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., 120.),
                modifiers: egui::Modifiers::NONE,
            }],
        };
        for events in [
            vec![],
            vec![Event::PointerMoved(start)],
            drag,
            vec![Event::PointerMoved(start + vec2(18., 10.))],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(800., 450.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let res = ui.allocate_rect(
                            ui.available_rect_before_wrap(),
                            egui::Sense::click_and_drag(),
                        );
                        app.navigate(&res, [800, 450]);
                    });
                },
            );
        }
        assert_eq!(app.state.world().world_data(), world);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
        app.orbit
    };
    let a = measure(Some(PointerButton::Secondary), 1., false);
    let b = measure(Some(PointerButton::Secondary), 2., true);
    assert!(a.pose.elevation > 0. && (a.pose.elevation * 2. + b.pose.elevation).abs() < 1e-5);
    assert!((a.pose.yaw * 2. - b.pose.yaw).abs() < 1e-5);
    let a = measure(Some(PointerButton::Middle), 1., false);
    let b = measure(Some(PointerButton::Middle), 0.5, true);
    assert!(
        a.pose.center[0].abs() > 0. && (a.pose.center[0] * 0.5 - b.pose.center[0]).abs() < 1e-5
    );
    assert!(measure(None, 2., false).pose.radius < measure(None, 1., false).pose.radius);
}
