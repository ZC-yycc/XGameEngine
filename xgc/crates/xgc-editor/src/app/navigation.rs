//! 观察机位只属于窗口。查看相机视锥和普通导航不改游戏机位，不进入撤销栈。
use super::{outliner::Tree, EditorApp, EditorState, EntityId};
use eframe::egui::{self, PointerButton};
use xgc_render::{
    look_at_rh, model_matrix, mul, perspective_rh_zo, Bounds, GpuError, Mat4, Renderer,
};
use xgc_world::World;

#[cfg(test)]
mod tests;

mod views;
use views::Grid;
#[derive(Clone, Copy, PartialEq)]
struct Pose {
    center: [f32; 3],
    radius: f32,
    yaw: f32,
    elevation: f32,
    fov: f32,
    ortho: bool,
}

#[derive(Clone)]
pub(super) struct Orbit {
    pending_focus: Option<(Vec<EntityId>, Option<Bounds>)>,
    pose: Pose,
    previous: Vec<Pose>,
    next: Vec<Pose>,
    grid: Grid,
    pub(super) shading: xgc_render::SceneShading,
}

impl Orbit {
    pub(super) fn bookmark(&self) -> Self {
        // 只恢复实际显示过的机位，不能把尚未处理的聚焦操作带回新世界。
        Self {
            pending_focus: None,
            ..self.clone()
        }
    }

    fn remember(&mut self, before: Pose) {
        if self.pose != before {
            if self.previous.len() == 64 {
                self.previous.remove(0);
            }
            self.previous.push(before);
            self.next.clear();
        }
    }
    pub(super) fn has_previous(&self) -> bool {
        !self.previous.is_empty()
    }
    pub(super) fn has_next(&self) -> bool {
        !self.next.is_empty()
    }

    pub(super) fn revisit(&mut self, forward: bool) {
        let (from, to) = if forward {
            (&mut self.next, &mut self.previous)
        } else {
            (&mut self.previous, &mut self.next)
        };
        if let Some(pose) = from.pop() {
            self.pending_focus = None;
            to.push(std::mem::replace(&mut self.pose, pose));
        }
    }

    pub(super) fn reset(&mut self, world: &World) {
        let old = self.pose;
        self.pose = Self::from_world(world).pose;
        self.pending_focus = None;
        self.remember(old);
    }

    pub(super) fn projection(&self) -> &'static str {
        if self.pose.ortho {
            "Orthographic"
        } else {
            "Perspective"
        }
    }

    pub(super) fn toggle_projection(&mut self) {
        let before = self.pose;
        self.pose.ortho = !self.pose.ortho;
        self.remember(before);
    }

    fn align(&mut self, axis: usize, sign: f32) {
        let before = self.pose;
        self.pending_focus = None;
        self.pose.ortho = true;
        use std::f32::consts::{FRAC_PI_2, PI};
        (self.pose.yaw, self.pose.elevation) = match axis {
            0 => (sign * FRAC_PI_2, 0.),
            1 => (0., sign * FRAC_PI_2),
            _ => (if sign < 0. { PI } else { 0. }, 0.),
        };
        self.remember(before);
    }

    pub(super) fn focus_bounds(&mut self, id: EntityId, (min, max): ([f32; 3], [f32; 3])) {
        self.pending_focus = Some((vec![id], Some(Bounds { min, max })));
    }

    /// 从斜后方观察镜头。远裁剪面通常远超场景尺寸，按当前构图距离取景。
    pub(super) fn inspect_camera(&mut self, eye: [f32; 3], forward: [f32; 3]) {
        let before = self.pose;
        self.pose.ortho = false;
        let distance = eye.iter().map(|v| v * v).sum::<f32>().sqrt().max(3.);
        self.pending_focus = None;
        self.pose.center = std::array::from_fn(|i| eye[i] + forward[i] * distance * 0.55);
        self.pose.radius = distance * 1.65;
        self.pose.yaw = (-forward[0]).atan2(-forward[2]) + 1.1;
        self.pose.elevation = 0.44;
        self.pose.fov = 55f32.to_radians();
        self.remember(before);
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
            previous: Vec::new(),
            next: Vec::new(),
            grid: Grid::default(),
            shading: xgc_render::SceneShading::Lit,
            pose: Pose {
                ortho: false,
                center: std::array::from_fn(|i| eye[i] - radius * back[i]),
                radius,
                yaw: back[0].atan2(back[2]),
                elevation: back[1].clamp(-1., 1.).asin().clamp(-1.56, 1.56),
                fov,
            },
        }
    }

    fn axes(&self) -> [[f32; 3]; 3] {
        let (sy, cy) = self.pose.yaw.sin_cos();
        let (se, ce) = if self.pose.elevation.abs() == std::f32::consts::FRAC_PI_2 {
            (self.pose.elevation.signum(), 0.)
        } else {
            self.pose.elevation.sin_cos()
        };
        [
            [cy, 0., -sy],
            [-se * sy, ce, -se * cy],
            [sy * ce, se, cy * ce],
        ]
    }

    pub fn view(&self, [width, height]: [u32; 2]) -> (Mat4, [f32; 3]) {
        let [_, up, back] = self.axes();
        let p = self.pose;
        // 正交视图的取景范围由缩放距离决定。观察点留出纵深，俯视时用机位自身的上方向。
        let distance = if p.ortho { 3. * p.radius } else { p.radius };
        let eye = std::array::from_fn(|i| p.center[i] + distance * back[i]);
        let view = look_at_rh(
            eye,
            p.center,
            if p.elevation.abs() > 1.56 {
                up
            } else {
                [0., 1., 0.]
            },
        );
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let near = (p.radius * 0.002).clamp(0.005, 1.);
        let far = (p.radius * 20.).max(1000.);
        let projection = if p.ortho {
            let h = p.radius * (p.fov * 0.5).tan();
            xgc_render::orthographic_rh(-h * aspect, h * aspect, -h, h, near, far)
        } else {
            perspective_rh_zo(p.fov, aspect, near, far)
        };
        (mul(projection, view), eye)
    }

    fn pan(&mut self, delta: egui::Vec2, height: f32) {
        let [right, up, _] = self.axes();
        let units = 2. * self.pose.radius * (self.pose.fov / 2.).tan() / height.max(1.);
        for i in 0..3 {
            self.pose.center[i] += units * (up[i] * delta.y - right[i] * delta.x);
        }
    }

    /// 近景下缩短一米长的手柄。按轴心的实际深度换算，模型轴心可以偏离取景中心。
    pub(super) fn handle_length(&self, mvp: Mat4, [x, y, z]: [f32; 3], height: f32) -> f32 {
        let depth = if self.pose.ortho {
            self.pose.radius
        } else {
            xgc_render::transform_point(mvp, [x, y, z, 1.])[3]
        };
        let units_per_point = 2. * depth * (self.pose.fov / 2.).tan() / height.max(1.);
        (96. * units_per_point).min(1.)
    }

    fn frame_bounds(&mut self, bounds: Bounds, [width, height]: [u32; 2]) {
        let center = bounds.center();
        let [right, up, back] = self.axes();
        let tan_y = (self.pose.fov / 2.).tan();
        let tan_x = tan_y * width.max(1) as f32 / height.max(1) as f32;
        // 每个角点的透视深度是 radius - z。按横纵两个视场中更紧的一边
        // 求最小距离，留出边距，并保证贴近视轴的角点也在近裁剪面之后。
        let mut radius = 0.1_f32;
        for point in bounds.corners() {
            let project =
                |axis: [f32; 3]| -> f32 { (0..3).map(|i| (point[i] - center[i]) * axis[i]).sum() };
            let z = project(back);
            let extent = (project(right).abs() / tan_x).max(project(up).abs() / tan_y);
            radius = if self.pose.ortho {
                radius.max(1.15 * extent).max((z + 0.005) / 2.998)
            } else {
                radius.max(z + 1.15 * extent).max((z + 0.005) / 0.998)
            };
        }
        if center.iter().all(|v| v.is_finite()) && radius.is_finite() {
            self.pose.center = center;
            self.pose.radius = radius;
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
        let Some((ids, bounds)) = self.pending_focus.take() else {
            return Ok(());
        };
        if state.is_playing() || state.selection() != ids {
            return Ok(());
        }
        let before = self.pose;
        let bounds = match bounds {
            Some(b) => Some(b),
            None => {
                let Ok(branches) = tree.selected_branches(state, &ids) else {
                    return Ok(());
                };
                let members = branches.into_iter().flatten().collect::<Vec<_>>();
                renderer.selection_bounds(state.world(), &members)?
            }
        };
        if let Some(bounds) = bounds {
            self.frame_bounds(bounds, size);
        } else if let Some(center) = ids.first().and_then(|id| state.entity_position(*id)) {
            // 相机、灯光等没有可见网格，保留观察距离，只把轴心移到视野中央。
            if center.iter().all(|v| v.is_finite()) {
                self.pose.center = center;
            }
        }
        self.remember(before);
        Ok(())
    }
}

impl EditorApp<'_> {
    pub(super) fn focus_selection(&mut self) {
        let ids = self.state.selection();
        self.orbit.pending_focus = (!ids.is_empty()).then_some((ids, None));
    }

    pub(super) fn navigate(&mut self, response: &egui::Response, size: [u32; 2]) {
        let rect = response.rect;
        let delta = response.drag_delta();
        let before = self.orbit.pose;
        if response.dragged_by(PointerButton::Secondary) {
            let speed = self.tools.orbit_speed * 0.008;
            let dy = if self.tools.invert_y {
                -delta.y
            } else {
                delta.y
            };
            self.orbit.pose.yaw -= delta.x * speed;
            self.orbit.pose.elevation = (self.orbit.pose.elevation + dy * speed).clamp(-1.56, 1.56);
        } else if response.dragged_by(PointerButton::Middle) {
            self.orbit.pan(delta * self.tools.pan_speed, rect.height());
        } else if response.hovered() {
            let scroll = response.ctx.input(|i| i.raw_scroll_delta.y);
            if scroll != 0.0 {
                self.orbit.pose.radius = (self.orbit.pose.radius
                    * (-scroll * 0.002 * self.tools.zoom_speed).exp())
                .clamp(0.1, 10000.);
            }
        }
        if before != self.orbit.pose {
            self.orbit.next.clear();
        }
        if self.placement.is_none() && response.clicked() {
            if let (Some(pos), Some(viewport)) = (
                response.ctx.input(super::clicks::primary_release),
                &mut self.viewport,
            ) {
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
                        if super::clicks::twice(response, id) {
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
    app.orbit.pan(egui::vec2(30., 10.), 450.);
    assert_ne!(app.orbit.pose.center, [0.; 3]);
    app.focus_selection();
    tests::apply_focus(&mut app, [800, 450]);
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
