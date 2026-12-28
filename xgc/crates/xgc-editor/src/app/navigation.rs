//! 观察机位只属于窗口。游戏相机只用于初始化观察方向和 Play，导航不进入撤销栈。
use super::EditorApp;
use eframe::egui::{self, PointerButton};
use xgc_render::{look_at_rh, model_matrix, mul, perspective_rh_zo, Mat4};
use xgc_world::World;

pub(super) struct Orbit {
    center: [f32; 3],
    radius: f32,
    yaw: f32,
    elevation: f32,
    fov: f32,
}

impl Orbit {
    pub fn from_world(world: &World) -> Self {
        let (eye, back, fov) = if let Some((_, camera, transform)) = world.active_camera() {
            let mut pose = transform;
            pose.scale = [1.; 3];
            let matrix = model_matrix(&pose);
            (
                pose.position,
                [matrix[8], matrix[9], matrix[10]],
                camera.fov_y_deg.clamp(5., 150.).to_radians(),
            )
        } else {
            ([5.; 3], [1. / 3.0_f32.sqrt(); 3], 60.0_f32.to_radians())
        };
        let radius = eye.iter().map(|n| n * n).sum::<f32>().sqrt().max(1.);
        Self {
            center: std::array::from_fn(|i| eye[i] - radius * back[i]),
            radius,
            yaw: back[0].atan2(back[2]),
            elevation: back[1].clamp(-1., 1.).asin().clamp(-1.56, 1.56),
            fov,
        }
    }

    pub fn view(&self, [width, height]: [u32; 2]) -> (Mat4, [f32; 3]) {
        let (sy, cy) = self.yaw.sin_cos();
        let (se, ce) = self.elevation.sin_cos();
        let back = [sy * ce, se, cy * ce];
        let eye = std::array::from_fn(|i| self.center[i] + self.radius * back[i]);
        let view = look_at_rh(eye, self.center, [0., 1., 0.]);
        let projection = perspective_rh_zo(
            self.fov,
            width as f32 / height.max(1) as f32,
            (self.radius * 0.002).clamp(0.005, 1.),
            (self.radius * 20.).max(1000.),
        );
        (mul(projection, view), eye)
    }

    fn pan(&mut self, delta: egui::Vec2, height: f32) {
        let (sy, cy) = self.yaw.sin_cos();
        let (se, ce) = self.elevation.sin_cos();
        let right = [cy, 0., -sy];
        let up = [-se * sy, ce, -se * cy];
        let units = 2. * self.radius * (self.fov / 2.).tan() / height.max(1.);
        for i in 0..3 {
            self.center[i] += units * (up[i] * delta.y - right[i] * delta.x);
        }
    }
}

impl EditorApp<'_> {
    pub(super) fn focus_selection(&mut self) {
        if let Some(id) = self.state.selected() {
            if let Some(center) = self.state.entity_position(id) {
                self.orbit.center = center;
                let size = self
                    .state
                    .entity_scale(id)
                    .unwrap_or([1.; 3])
                    .into_iter()
                    .map(f32::abs)
                    .fold(0.2, f32::max);
                self.orbit.radius = (1.5 * size / (self.orbit.fov / 2.).tan()).clamp(0.1, 10000.);
            }
        }
    }

    pub(super) fn navigate(&mut self, response: &egui::Response, size: [u32; 2]) {
        let rect = response.rect;
        let delta = response.drag_delta();
        if response.dragged_by(PointerButton::Secondary) {
            self.orbit.yaw -= delta.x * 0.008;
            self.orbit.elevation = (self.orbit.elevation + delta.y * 0.008).clamp(-1.56, 1.56);
        } else if response.dragged_by(PointerButton::Middle) {
            self.orbit.pan(delta, rect.height());
        } else if response.hovered() {
            let scroll = response.ctx.input(|i| i.raw_scroll_delta.y);
            if scroll != 0.0 {
                self.orbit.radius =
                    (self.orbit.radius * (-scroll * 0.002).exp()).clamp(0.1, 10000.);
            }
        }
        if response.clicked() || response.double_clicked() {
            if let (Some(pos), Some(viewport)) =
                (response.interact_pointer_pos(), &mut self.viewport)
            {
                let p = (pos - rect.min) / rect.size();
                match viewport.renderer.pick(
                    self.state.world(),
                    self.orbit.view(size),
                    [p.x * 2. - 1., 1. - p.y * 2.],
                ) {
                    Ok(id) => {
                        self.state.select(id);
                        if id.is_some() {
                            self.object_query.clear();
                        }
                        if response.double_clicked() {
                            self.focus_selection();
                        }
                    }
                    Err(e) => self.status = Some(format!("拾取失败：{e}")),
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

    pub(super) fn compass(&self, p: &egui::Painter, rect: egui::Rect) {
        let center = rect.left_bottom() + egui::vec2(48., -48.);
        let (sy, cy) = self.orbit.yaw.sin_cos();
        let (se, ce) = self.orbit.elevation.sin_cos();
        let axes = [
            egui::vec2(cy, sy * se),
            egui::vec2(0., -ce),
            egui::vec2(-sy, cy * se),
        ];
        p.circle_filled(center, 38., egui::Color32::from_black_alpha(132));
        for (i, axis) in axes.into_iter().enumerate() {
            let color = super::theme::AXES[i];
            p.line_segment([center, center + axis * 22.], egui::Stroke::new(2., color));
            p.text(
                center + axis * 29.,
                egui::Align2::CENTER_CENTER,
                ["X", "Y", "Z"][i],
                egui::FontId::monospace(12.),
                color,
            );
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
    app.orbit.yaw = std::f32::consts::FRAC_PI_2;
    let (_, eye) = app.orbit.view([800, 450]);
    assert!((eye[0] - 5.).abs() < 0.0001 && eye[2].abs() < 0.0001);
    app.orbit.pan(egui::vec2(30., 10.), 450.);
    assert_ne!(app.orbit.center, [0.; 3]);
    app.focus_selection();
    assert_eq!(app.orbit.center, [0.; 3]);
    let ctx = egui::Context::default();
    let radius = app.orbit.radius;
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
    assert!(app.orbit.radius < radius);
    assert_eq!(app.state.world().state_hash(), hash);
    assert!(!app.state.can_undo() && !app.state.is_dirty());
}
