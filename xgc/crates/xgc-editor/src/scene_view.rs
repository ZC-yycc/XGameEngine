//! 场景观察机位只读世界，取景、投影与历史不写入玩家相机或场景撤销栈。
use crate::EditorState;
use std::sync::Arc;
use xgc_base::EntityId;
use xgc_render::{
    look_at_rh, model_matrix, mul, perspective_rh_zo, Bounds, GpuError, Mat4, Renderer,
};
use xgc_world::World;

#[cfg(test)]
pub(crate) mod first_frame;
pub(crate) mod flags;
mod guides;
pub(crate) mod lens;
pub(crate) mod picking;
#[cfg(test)]
mod tests;

#[derive(Clone)]
struct Focus {
    context: Arc<()>,
    selection: Vec<EntityId>,
    bounds: Option<Bounds>,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Grid {
    pub visible: bool,
    pub normal: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Pose {
    pub center: [f32; 3],
    pub radius: f32,
    pub yaw: f32,
    pub elevation: f32,
    pub fov: f32,
    pub ortho: bool,
}

#[derive(Clone)]
pub(crate) struct Orbit {
    pending_focus: Option<Focus>,
    pub(crate) pose: Pose,
    previous: Vec<Pose>,
    next: Vec<Pose>,
    pub(crate) grid: Grid,
    pub(crate) shading: xgc_render::SceneShading,
}

impl Orbit {
    fn remember(&mut self, before: Pose) {
        if self.pose != before {
            if self.previous.len() == 64 {
                self.previous.remove(0);
            }
            self.previous.push(before);
            self.next.clear();
        }
    }
    pub(crate) fn has_previous(&self) -> bool {
        !self.previous.is_empty()
    }
    pub(crate) fn has_next(&self) -> bool {
        !self.next.is_empty()
    }

    pub(crate) fn revisit(&mut self, forward: bool) {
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

    pub(crate) fn reset(&mut self, world: &World) {
        let old = self.pose;
        self.pose = Self::from_world(world).pose;
        self.pending_focus = None;
        self.remember(old);
    }

    pub(crate) fn projection(&self) -> &'static str {
        if self.pose.ortho {
            "Orthographic"
        } else {
            "Perspective"
        }
    }

    pub(crate) fn toggle_projection(&mut self) {
        let before = self.pose;
        self.pose.ortho = !self.pose.ortho;
        self.remember(before);
    }

    pub(crate) fn align(&mut self, axis: usize, sign: f32) {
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

    pub(crate) fn focus_selection(&mut self, state: &EditorState) {
        let selection = state.selection();
        self.pending_focus = (!state.is_playing() && !selection.is_empty()).then(|| Focus {
            selection,
            bounds: None,
            context: state.edit_context.clone(),
        });
    }

    pub(crate) fn focus_bounds(
        &mut self,
        state: &EditorState,
        id: EntityId,
        (min, max): ([f32; 3], [f32; 3]),
    ) {
        self.pending_focus = (state.selected() == Some(id) && !state.is_playing()).then(|| Focus {
            selection: vec![id],
            bounds: Some(Bounds { min, max }),
            context: state.edit_context.clone(),
        });
    }

    /// 进入试玩只记下已显示的机位，不能把未处理的动作还给另一份世界。
    pub(crate) fn bookmark(&self) -> Self {
        Self {
            pending_focus: None,
            ..self.clone()
        }
    }

    /// 从斜后方观察镜头。远裁剪面通常远超场景尺寸，按当前构图距离取景。
    pub(crate) fn inspect_camera(&mut self, eye: [f32; 3], forward: [f32; 3]) {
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

    /// 连续导航不写入场景或单步机位历史，但改变观察位置后不能再前进到旧路径。
    fn navigate(&mut self, change: impl FnOnce(&mut Pose)) {
        let before = self.pose;
        change(&mut self.pose);
        if before != self.pose {
            self.next.clear();
        }
    }

    pub(crate) fn pan(&mut self, [dx, dy]: [f32; 2], height: f32) {
        let [right, up, _] = self.axes();
        self.navigate(|pose| {
            let units = 2. * pose.radius * (pose.fov / 2.).tan() / height.max(1.);
            for i in 0..3 {
                pose.center[i] += units * (up[i] * dy - right[i] * dx);
            }
        });
    }

    pub(crate) fn turn(&mut self, [dx, dy]: [f32; 2], speed: f32, invert_y: bool) {
        self.navigate(|pose| {
            let speed = speed * 0.008;
            let dy = if invert_y { -dy } else { dy };
            pose.yaw -= dx * speed;
            pose.elevation = (pose.elevation + dy * speed).clamp(-1.56, 1.56);
        });
    }

    pub(crate) fn zoom(&mut self, scroll: f32, speed: f32) {
        self.navigate(|pose| {
            pose.radius = (pose.radius * (-scroll * 0.002 * speed).exp()).clamp(0.1, 10000.);
        });
    }

    /// 近景下缩短一米长的手柄。按轴心的实际深度换算，模型轴心可以偏离取景中心。
    pub(crate) fn handle_length(&self, mvp: Mat4, [x, y, z]: [f32; 3], height: f32) -> f32 {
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

    /// 停靠布局未给出有效尺寸时继续等待。仅在真正取景时索取完整层级，避免每帧构造树。
    pub(crate) fn apply_focus<'a>(
        &mut self,
        state: &EditorState,
        renderer: &mut Renderer,
        size: [u32; 2],
        rows: impl FnOnce() -> &'a [(EntityId, usize, bool)],
    ) -> Result<(), GpuError> {
        if size.contains(&0) {
            return Ok(());
        }
        let Some(request) = self.pending_focus.take() else {
            return Ok(());
        };
        if state.is_playing()
            || !Arc::ptr_eq(&request.context, &state.edit_context)
            || state.selection() != request.selection
        {
            return Ok(());
        }
        let before = self.pose;
        let bounds = match request.bounds {
            Some(b) => Some(b),
            None => {
                let Ok(roots) = state.world().selection_roots(&request.selection) else {
                    return Ok(());
                };
                let members = crate::hierarchy::members(rows(), &roots).collect::<Vec<_>>();
                renderer.selection_bounds(state.world(), &members)?
            }
        };
        if let Some(bounds) = bounds {
            self.frame_bounds(bounds, size);
        } else if let Some(center) = request
            .selection
            .first()
            .and_then(|id| state.entity_position(*id))
        {
            // 没有可见网格时保留观察距离，聚焦首个选择的轴心。
            if center.iter().all(|v| v.is_finite()) {
                self.pose.center = center;
            }
        }
        self.remember(before);
        Ok(())
    }
}
