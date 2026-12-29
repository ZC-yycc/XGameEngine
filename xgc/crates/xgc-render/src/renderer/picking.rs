//! 编辑视口按模型姿态拾取和聚焦。仅响应请求时遍历三角形，不读回 GPU。
use crate::camera::{cross, dot, invert, sub, transform_point, Mat4};
use crate::{
    animated_pose,
    draw::{build_draw_list_for_camera, selection_draw_list},
    morph, Bounds, DrawItem, GpuError, Mesh, Renderer,
};
use std::borrow::Cow;
use xgc_base::EntityId;
use xgc_world::World;

// 静态几何直接借用。聚焦和拾取都取当前动画帧的变形顶点，不推进动画时钟。
fn positions<'a>(mesh: &'a Mesh, item: &DrawItem) -> Cow<'a, [[f32; 3]]> {
    if item.pose.is_none() && mesh.morph.is_none() {
        return Cow::Borrowed(&mesh.positions);
    }
    let weights = morph::effective_weights(mesh, item);
    Cow::Owned(morph::deform_geometry(mesh, weights.as_deref(), item.pose.as_deref()).0)
}

// 与 GPU 的 draw / draw_indexed 一致。Fox 没有索引，按连续三个顶点组面。
fn triangles<'a>(
    vertices: &'a [[f32; 3]],
    indices: &'a [u32],
) -> impl Iterator<Item = [[f32; 3]; 3]> + 'a {
    let sequential = if indices.is_empty() { vertices } else { &[] };
    sequential
        .chunks_exact(3)
        .map(|v| [v[0], v[1], v[2]])
        .chain(
            indices
                .chunks_exact(3)
                .map(|i| [i[0], i[1], i[2]].map(|n| vertices[n as usize])),
        )
}

impl Renderer {
    /// 编辑器聚焦请求的世界包围盒。先限定所选分支，再读模型，避免无关缺图阻塞取景。
    pub fn selection_bounds(
        &mut self,
        world: &World,
        ids: &[EntityId],
    ) -> Result<Option<Bounds>, GpuError> {
        let mut list = selection_draw_list(world, ids);
        animated_pose::resolve(&mut self.meshes, &mut list, &mut self.animated_poses)?;
        let mut bounds = Bounds::EMPTY;
        for item in &list.items {
            let Some(mesh) = self
                .meshes
                .get(&item.model)
                .map_err(|e| GpuError::Mesh(e.to_string()))?
            else {
                continue;
            };
            let vertices = positions(mesh, item);
            for [x, y, z] in triangles(&vertices, &mesh.indices).flatten() {
                let [x, y, z, _] = transform_point(item.transform, [x, y, z, 1.]);
                if [x, y, z].iter().all(|v| v.is_finite()) {
                    bounds.union_point([x, y, z]);
                }
            }
        }
        self.animated_poses.recycle(&mut list);
        Ok((!bounds.is_empty()).then_some(bounds))
    }

    /// 输入 WebGPU 规范设备坐标，近远平面之间最近的三角形胜出。
    pub fn pick(
        &mut self,
        world: &World,
        (matrix, eye): (Mat4, [f32; 3]),
        ndc: [f32; 2],
        include: impl Fn(EntityId) -> bool,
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
        // 先排除不可拾取项，最近命中才能穿过前景落到下一层。
        list.retain_entities(include);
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
            let vertices = positions(mesh, item);
            for [a, b, c] in triangles(&vertices, &mesh.indices) {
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
    assert_eq!(
        renderer.pick(&world, camera, [0.0, 0.0], |_| true).unwrap(),
        front
    );
    assert_eq!(
        renderer.pick(&world, camera, [0.0, 0.9], |_| true).unwrap(),
        None
    );
    assert_eq!(world.state_hash(), hash);
}
