//! 编辑视口按相机的实际 LOD 和姿态拾取。只有点击才遍历三角形，不读回 GPU。
use crate::camera::{cross, dot, invert, sub, transform_point, Mat4};
use crate::{animated_pose, draw::build_draw_list_for_camera, morph, GpuError, Renderer};
use xgc_base::EntityId;
use xgc_world::World;

impl Renderer {
    /// 输入 WebGPU 规范设备坐标，近远平面之间最近的三角形胜出。
    pub fn pick(
        &mut self,
        world: &World,
        (matrix, eye): (Mat4, [f32; 3]),
        ndc: [f32; 2],
    ) -> Result<Option<EntityId>, GpuError> {
        let Some(inv) = invert(matrix) else {
            return Ok(None);
        };
        let unproject = |z| {
            let [x, y, z, w] = transform_point(inv, [ndc[0], ndc[1], z, 1.0]);
            [x / w, y / w, z / w]
        };
        let from = unproject(0.0);
        let to = unproject(1.0);
        let mut best = 1.0;
        let mut hit = None;
        let mut list = build_draw_list_for_camera(world, eye, self.lod_bias);
        animated_pose::resolve(&mut self.meshes, &mut list, &mut self.animated_poses)?;
        for item in &list.items {
            let Some(mesh) = self
                .meshes
                .get(&item.model)
                .map_err(|e| GpuError::Mesh(e.to_string()))?
            else {
                continue;
            };
            let Some(local) = invert(item.transform) else {
                continue;
            };
            // 在局部空间求交，保留线段参数，非均匀缩放时也可直接比较深度。
            let point = |[x, y, z]: [f32; 3]| {
                let [x, y, z, _] = transform_point(local, [x, y, z, 1.0]);
                [x, y, z]
            };
            let origin = point(from);
            let ray = sub(point(to), origin);
            let deformed;
            let positions = if item.pose.is_some() || mesh.morph.is_some() {
                let weights = morph::effective_weights(mesh, item);
                deformed = morph::deform_geometry(mesh, weights.as_deref(), item.pose.as_deref()).0;
                &deformed
            } else {
                &mesh.positions
            };
            for tri in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| positions[i as usize]);
                let (ab, ac) = (sub(b, a), sub(c, a));
                let p = cross(ray, ac);
                let det = dot(ab, p);
                if det.abs() < 1e-9 {
                    continue;
                }
                let offset = sub(origin, a);
                let u = dot(offset, p) / det;
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                let q = cross(offset, ab);
                let v = dot(ray, q) / det;
                let t = dot(ac, q) / det;
                if v >= 0.0 && u + v <= 1.0 && (0.0..best).contains(&t) {
                    best = t;
                    hit = Some(item.entity);
                }
            }
        }
        self.animated_poses.recycle(&mut list);
        Ok(hit)
    }
}

#[test]
fn picking_respects_depth_scale_and_empty_space() {
    use xgc_world::{GlobalTransform, MeshRenderer};
    let mut world = World::new();
    let mut renderer = Renderer::new(crate::MeshCache::new("."));
    let mut front = None;
    for z in [2.0, 0.0, 7.0] {
        let key = world.spawn((
            GlobalTransform {
                position: [0.0, 0.0, z],
                scale: [1.5, 0.5, 1.0],
                ..Default::default()
            },
            MeshRenderer {
                model: "builtin://cube".into(),
            },
        ));
        if z == 2.0 {
            front = world.entity(key);
        }
    }
    let eye = [0.0, 0.0, 5.0];
    let camera = (
        crate::mul(
            crate::perspective_rh_zo(1.0, 1.0, 0.1, 100.0),
            crate::look_at_rh(eye, [0.0; 3], [0.0, 1.0, 0.0]),
        ),
        eye,
    );
    let hash = world.state_hash();
    assert!(front.is_some());
    assert_eq!(renderer.pick(&world, camera, [0.0, 0.0]).unwrap(), front);
    assert_eq!(renderer.pick(&world, camera, [0.0, 0.9]).unwrap(), None);
    assert_eq!(world.state_hash(), hash);
}
