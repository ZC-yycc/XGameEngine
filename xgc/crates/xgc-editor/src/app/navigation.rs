//! 观察机位只属于窗口。查看相机视锥和普通导航不改游戏机位，不进入撤销栈。
use super::{outliner::Tree, EditorApp, EditorState, EntityId};
use eframe::egui::{self, PointerButton};
use xgc_render::{
    look_at_rh, model_matrix, mul, perspective_rh_zo, Bounds, GpuError, Mat4, Renderer,
};
use xgc_world::World;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(super) struct Orbit {
    pending_focus: Option<(EntityId, Option<Bounds>)>,
    center: [f32; 3],
    radius: f32,
    yaw: f32,
    elevation: f32,
    fov: f32,
}

impl Orbit {
    pub(super) fn focus_bounds(&mut self, id: EntityId, (min, max): ([f32; 3], [f32; 3])) {
        self.pending_focus = Some((id, Some(Bounds { min, max })));
    }

    /// 从斜后方观察镜头。远裁剪面通常远超场景尺寸，按当前构图距离取景。
    pub(super) fn inspect_camera(&mut self, eye: [f32; 3], forward: [f32; 3]) {
        let distance = eye.iter().map(|v| v * v).sum::<f32>().sqrt().max(3.);
        self.pending_focus = None;
        self.center = std::array::from_fn(|i| eye[i] + forward[i] * distance * 0.55);
        self.radius = distance * 1.65;
        self.yaw = (-forward[0]).atan2(-forward[2]) + 1.1;
        self.elevation = 0.44;
        self.fov = 55f32.to_radians();
    }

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
            pending_focus: None,
            center: std::array::from_fn(|i| eye[i] - radius * back[i]),
            radius,
            yaw: back[0].atan2(back[2]),
            elevation: back[1].clamp(-1., 1.).asin().clamp(-1.56, 1.56),
            fov,
        }
    }

    fn axes(&self) -> [[f32; 3]; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (se, ce) = self.elevation.sin_cos();
        [
            [cy, 0., -sy],
            [-se * sy, ce, -se * cy],
            [sy * ce, se, cy * ce],
        ]
    }

    pub fn view(&self, [width, height]: [u32; 2]) -> (Mat4, [f32; 3]) {
        let [_, _, back] = self.axes();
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
        let [right, up, _] = self.axes();
        let units = 2. * self.radius * (self.fov / 2.).tan() / height.max(1.);
        for i in 0..3 {
            self.center[i] += units * (up[i] * delta.y - right[i] * delta.x);
        }
    }

    /// 近景下缩短一米长的手柄。按轴心的实际深度换算，模型轴心可以偏离取景中心。
    pub(super) fn handle_length(&self, mvp: Mat4, [x, y, z]: [f32; 3], height: f32) -> f32 {
        let depth = xgc_render::transform_point(mvp, [x, y, z, 1.])[3];
        let units_per_point = 2. * depth * (self.fov / 2.).tan() / height.max(1.);
        (96. * units_per_point).min(1.)
    }

    fn frame_bounds(&mut self, bounds: Bounds, [width, height]: [u32; 2]) {
        let center = bounds.center();
        let [right, up, back] = self.axes();
        let tan_y = (self.fov / 2.).tan();
        let tan_x = tan_y * width.max(1) as f32 / height.max(1) as f32;
        // 每个角点的透视深度是 radius - z。按横纵两个视场中更紧的一边
        // 求最小距离，留出边距，并保证贴近视轴的角点也在近裁剪面之后。
        let mut radius = 0.1_f32;
        for point in bounds.corners() {
            let project =
                |axis: [f32; 3]| -> f32 { (0..3).map(|i| (point[i] - center[i]) * axis[i]).sum() };
            let z = project(back);
            let extent = (project(right).abs() / tan_x).max(project(up).abs() / tan_y);
            radius = radius.max(z + 1.15 * extent).max((z + 0.005) / 0.998);
        }
        if center.iter().all(|v| v.is_finite()) && radius.is_finite() {
            self.center = center;
            self.radius = radius;
        }
    }

    /// 必须等停靠面板完成布局，才能使用本帧视口尺寸和已加载的模型。
    pub(super) fn apply_focus(
        &mut self,
        state: &EditorState,
        tree: &mut Tree,
        renderer: &mut Renderer,
        size: [u32; 2],
    ) -> Result<(), GpuError> {
        let Some((id, bounds)) = self.pending_focus.take() else {
            return Ok(());
        };
        if state.is_playing() || state.selected() != Some(id) {
            return Ok(());
        }
        if let Some(bounds) = bounds {
            self.frame_bounds(bounds, size);
            return Ok(());
        }
        let ids = tree.branch(state, id);
        if let Some(bounds) = renderer.selection_bounds(state.world(), &ids)? {
            self.frame_bounds(bounds, size);
        } else if let Some(center) = state.entity_position(id) {
            // 相机、灯光等没有可见网格，保留观察距离，只把轴心移到视野中央。
            if center.iter().all(|v| v.is_finite()) {
                self.center = center;
            }
        }
        Ok(())
    }
}

impl EditorApp<'_> {
    pub(super) fn focus_selection(&mut self) {
        self.orbit.pending_focus = self.state.selected().map(|id| (id, None));
    }

    pub(super) fn navigate(&mut self, response: &egui::Response, size: [u32; 2]) {
        let rect = response.rect;
        let delta = response.drag_delta();
        if response.dragged_by(PointerButton::Secondary) {
            let speed = self.tools.orbit_speed * 0.008;
            let dy = if self.tools.invert_y {
                -delta.y
            } else {
                delta.y
            };
            self.orbit.yaw -= delta.x * speed;
            self.orbit.elevation = (self.orbit.elevation + dy * speed).clamp(-1.56, 1.56);
        } else if response.dragged_by(PointerButton::Middle) {
            self.orbit.pan(delta * self.tools.pan_speed, rect.height());
        } else if response.hovered() {
            let scroll = response.ctx.input(|i| i.raw_scroll_delta.y);
            if scroll != 0.0 {
                self.orbit.radius = (self.orbit.radius
                    * (-scroll * 0.002 * self.tools.zoom_speed).exp())
                .clamp(0.1, 10000.);
            }
        }
        if self.placement.is_none() && (response.clicked() || response.double_clicked()) {
            if let (Some(pos), Some(viewport)) =
                (response.interact_pointer_pos(), &mut self.viewport)
            {
                let p = (pos - rect.min) / rect.size();
                match viewport.renderer.pick(
                    self.state.world(),
                    self.orbit.view(size),
                    [p.x * 2. - 1., 1. - p.y * 2.],
                    |id| self.tree.pickable(id),
                ) {
                    Ok(hit) => {
                        let id = hit.map(|v| v.entity);
                        self.state.select(id);
                        if id.is_some() {
                            self.object_query.clear();
                        }
                        if response.double_clicked() {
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
    tests::apply_focus(&mut app, [800, 450]);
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
    assert!(a.elevation > 0. && (a.elevation * 2. + b.elevation).abs() < 1e-5);
    assert!((a.yaw * 2. - b.yaw).abs() < 1e-5);
    let a = measure(Some(PointerButton::Middle), 1., false);
    let b = measure(Some(PointerButton::Middle), 0.5, true);
    assert!(a.center[0].abs() > 0. && (a.center[0] * 0.5 - b.center[0]).abs() < 1e-5);
    assert!(measure(None, 2., false).radius < measure(None, 1., false).radius);
}
