//! 相机取景和视锥共用同一投影，非法参数只反馈给作者，不改相机。
use xgc_base::EntityId;
use xgc_render::{camera_projection, Mat4};
use xgc_world::{Camera, GlobalTransform, World};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Lens {
    pub(crate) view: (Mat4, [f32; 3]),
    pub(crate) near: f32,
    pub(crate) far: f32,
}

impl Lens {
    pub(crate) fn read(
        world: &World,
        id: EntityId,
        [w, h]: [u32; 2],
    ) -> Result<Self, &'static str> {
        let key = world.key(id).ok_or("Camera removed")?;
        let camera = world.get::<Camera>(key).ok_or("Camera removed")?;
        let pose = world
            .get::<GlobalTransform>(key)
            .ok_or("Missing world transform")?;
        if !(camera.fov_y_deg > 0. && camera.fov_y_deg < 180.) {
            return Err("Vertical FOV must be between 0° and 180°");
        }
        if !camera.near.is_finite() || camera.near <= 0. {
            return Err("Near plane must be positive");
        }
        let near = camera.near.max(0.0001);
        if !camera.far.is_finite() || camera.far <= near {
            return Err("Far plane must be beyond the near plane");
        }
        let view = camera_projection(camera, pose, w, h);
        if !view.0.iter().all(|x| x.is_finite()) || xgc_render::invert(view.0).is_none() {
            return Err("Invalid camera projection");
        }
        Ok(Self {
            view,
            near,
            far: camera.far,
        })
    }

    pub(crate) fn forward(self) -> [f32; 3] {
        [self.view.0[3], self.view.0[7], self.view.0[11]]
    }

    pub(crate) fn plane(self, depth: f32) -> [[f32; 3]; 4] {
        let (matrix, eye) = self.view;
        // 透视矩阵前两行分别为右、上方向乘以各轴焦距。取倒数得到单位深度的半宽和半高。
        // 避免远裁剪面很远时反投影 z=1 引起的齐次除零。
        let axis = |row: usize| {
            let v = [matrix[row], matrix[row + 4], matrix[row + 8]];
            let sq = v.iter().map(|x| x * x).sum::<f32>();
            v.map(|x| x / sq)
        };
        let (right, up, forward) = (axis(0), axis(1), self.forward());
        [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y)| {
            std::array::from_fn(|i| eye[i] + depth * (forward[i] + right[i] * x + up[i] * y))
        })
    }
}
