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
    let weights = morph::effective_weights(mesh, item);
    mesh.deformed_positions(weights.as_deref(), item.pose.as_deref())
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

/// 拾取和放置共用最近三角形及世界交点，避免从实体原点反推表面高度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickHit {
    pub entity: EntityId,
    pub position: [f32; 3],
}

/// 同一条裁剪线段也可用于没有可见网格时的工作平面求交。
pub fn view_segment(matrix: Mat4, ndc: [f32; 2]) -> Option<[[f32; 3]; 2]> {
    let inv = invert(matrix)?;
    let segment = [0., 1.].map(|z| {
        let [x, y, z, w] = transform_point(inv, [ndc[0], ndc[1], z, 1.0]);
        [x / w, y / w, z / w]
    });
    segment
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(segment)
}

impl Renderer {
    /// 编辑器聚焦请求的世界包围盒。先限定所选分支，再读模型，避免无关缺图阻塞取景。
    pub fn selection_bounds(
        &mut self,
        world: &World,
        ids: &[EntityId],
    ) -> Result<Option<Bounds>, GpuError> {
        let mut bounds = Bounds::EMPTY;
        self.visit_selection_triangles(world, ids, None, |triangle| {
            for point in triangle {
                bounds.union_point(point);
            }
        })?;
        Ok((!bounds.is_empty()).then_some(bounds))
    }

    /// 交给工具当前姿态的世界三角形，避免预览和聚焦各自读模型或保留整份变形网格。
    pub fn visit_selection_triangles(
        &mut self,
        world: &World,
        ids: &[EntityId],
        eye: Option<[f32; 3]>,
        mut visit: impl FnMut([[f32; 3]; 3]),
    ) -> Result<(), GpuError> {
        let mut list = selection_draw_list(world, ids, eye.map(|e| (e, self.lod_bias)));
        animated_pose::resolve(&mut self.meshes, &mut list, &mut self.animated_poses)?;
        for item in &list.items {
            let Some(mesh) = self
                .meshes
                .get(&item.model)
                .map_err(|e| GpuError::Mesh(e.to_string()))?
            else {
                continue;
            };
            let vertices = positions(mesh, item);
            for local in triangles(&vertices, &mesh.indices) {
                let triangle = local.map(|[x, y, z]| {
                    let [x, y, z, _] = transform_point(item.transform, [x, y, z, 1.]);
                    [x, y, z]
                });
                if triangle.iter().flatten().all(|v| v.is_finite()) {
                    visit(triangle);
                }
            }
        }
        self.animated_poses.recycle(&mut list);
        Ok(())
    }

    /// 用本视口的实际偏置查模型。即使同一资产出现在多个距离档也按声明区分。
    pub fn view_lod(
        &self,
        world: &World,
        key: xgc_base::EntityKey,
        eye: [f32; 3],
    ) -> Option<usize> {
        let model = crate::explain_draw_model(world, key, eye, self.lod_bias).ok()?;
        world
            .get::<xgc_world::LodGroup>(key)?
            .levels
            .iter()
            .position(|level| std::ptr::eq(level.model.as_str(), model))
    }

    /// 框选只接收投影全部落在框内的可绘制网格，屏幕后方、被近远裁面切开的模型不进入结果。
    /// 与单击共用相机、LOD、蒙皮、形变和禁选过滤。框选允许选中遮挡后的完整物体。
    pub fn enclosed_meshes(
        &mut self,
        world: &World,
        (matrix, eye): (Mat4, [f32; 3]),
        min: [f32; 2],
        max: [f32; 2],
        include: impl Fn(EntityId) -> bool,
    ) -> Result<Vec<EntityId>, GpuError> {
        // 框选与单点拾取都不能向上一帧的渲染采样追加线程记录。
        let mut list = build_draw_list_for_camera(world, eye, self.lod_bias, &Default::default());
        list.retain_entities(include);
        animated_pose::resolve(&mut self.meshes, &mut list, &mut self.animated_poses)?;
        let mut hits = Vec::new();
        for item in &list.items {
            let Some(mesh) = self
                .meshes
                .get(&item.model)
                .map_err(|e| GpuError::Mesh(e.to_string()))?
            else {
                continue;
            };
            let mvp = crate::camera::mul(matrix, item.transform);
            let vertices = positions(mesh, item);
            if vertices.len() < 3 || (!mesh.indices.is_empty() && mesh.indices.len() < 3) {
                continue;
            }
            if triangles(&vertices, &mesh.indices)
                .flatten()
                .all(|[x, y, z]| {
                    let [x, y, z, w] = transform_point(mvp, [x, y, z, 1.]);
                    w.is_finite()
                        && w > 0.
                        && (0.0..=w).contains(&z)
                        && (min[0] * w..=max[0] * w).contains(&x)
                        && (min[1] * w..=max[1] * w).contains(&y)
                })
            {
                hits.push(item.entity);
            }
        }
        self.animated_poses.recycle(&mut list);
        hits.sort_unstable();
        hits.dedup();
        Ok(hits)
    }

    /// 输入 WebGPU 规范设备坐标，近远平面之间最近的三角形胜出。
    pub fn pick(
        &mut self,
        world: &World,
        (matrix, eye): (Mat4, [f32; 3]),
        ndc: [f32; 2],
        include: impl Fn(EntityId) -> bool,
    ) -> Result<Option<PickHit>, GpuError> {
        let Some([from, to]) = view_segment(matrix, ndc) else {
            return Ok(None);
        };
        let mut best = 1.0;
        let mut hit = None;
        // 拾取不计入最近一次视图绘制的工作线程数。
        let mut list = build_draw_list_for_camera(world, eye, self.lod_bias, &Default::default());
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
        Ok(hit.map(|entity| PickHit {
            entity,
            position: std::array::from_fn(|i| from[i] + best * (to[i] - from[i])),
        }))
    }
}

#[test]
fn gizmos_edges_and_labels_use_the_same_lod_and_quality_bias() {
    use xgc_world::{GlobalTransform, LodGroup, LodLevel};
    let mut world = World::new();
    let key = world.spawn((
        GlobalTransform::default(),
        LodGroup {
            levels: [
                ("builtin://cube", 5.),
                ("builtin://quad", 15.),
                ("builtin://quad", 25.),
            ]
            .map(|(model, max_distance)| LodLevel {
                model: model.to_string(),
                max_distance,
            })
            .to_vec(),
        },
    ));
    let id = world.entity(key).unwrap();
    let mut renderer = Renderer::new(crate::MeshCache::new("."));
    for (distance, bias, index, faces) in [
        (2., 1., Some(0), 12),
        (8., 1., Some(1), 2),
        (18., 1., Some(2), 2),
        (8., 2., Some(0), 12),
        (30., 1., None, 0),
    ] {
        let eye = [0., 0., distance];
        renderer.set_lod_bias(bias);
        assert_eq!(renderer.view_lod(&world, key, eye), index);
        let mut count = 0;
        renderer
            .visit_selection_triangles(&world, &[id], Some(eye), |_| count += 1)
            .unwrap();
        assert_eq!(count, faces);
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
    let hit = renderer
        .pick(&world, camera, [0., 0.], |_| true)
        .unwrap()
        .unwrap();
    assert_eq!(Some(hit.entity), front);
    assert!((hit.position[2] - 2.5).abs() < 1e-4);
    let behind = renderer
        .pick(&world, camera, [0., 0.], |id| Some(id) != front)
        .unwrap()
        .unwrap();
    assert!((behind.position[2] - 0.5).abs() < 1e-4);
    assert_eq!(
        renderer.pick(&world, camera, [0.0, 0.9], |_| true).unwrap(),
        None
    );
    assert_eq!(world.state_hash(), hash);
}

// 逐顶点比，不用仅有包围盒相同的姿态代替实际拾取。
#[test]
fn model_clip_positions_agree_with_picker() {
    use crate::MeshCache;
    use xgc_world::{Animator, GlobalTransform, MeshRenderer};
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame/Resources");
    let mesh = crate::load_model(&root.join("Fox.gltf")).unwrap();
    assert!(mesh.preview_positions(Some(("Missing", 0.0))).is_none());
    assert!(mesh.preview_positions(Some(("Walk", f32::NAN))).is_none());
    let mut renderer = Renderer::new(MeshCache::new(root));
    let mut world = World::new();
    for name in ["Run", "Survey", "Walk"] {
        let end = mesh
            .animations
            .as_ref()
            .unwrap()
            .clip(name)
            .unwrap()
            .duration;
        for time in [0., 0.21, end] {
            let k = world.spawn((
                GlobalTransform::default(),
                MeshRenderer {
                    model: "Fox.gltf".into(),
                },
                Animator {
                    clip: name.into(),
                    time,
                    looping: false,
                    ..Default::default()
                },
            ));
            let mut triangles = Vec::new();
            renderer
                .visit_selection_triangles(&world, &[world.entity(k).unwrap()], None, |t| {
                    triangles.extend(t)
                })
                .unwrap();
            let preview = mesh.preview_positions(Some((name, time))).unwrap();
            assert_eq!(triangles.len(), preview.len());
            let error = triangles
                .iter()
                .flatten()
                .zip(preview.iter().flatten())
                .map(|(a, b)| (a - b).abs())
                .fold(0f32, f32::max);
            assert!(error < 1e-4, "{name} {time} 误差 {error}");
            assert!(world.despawn(k));
        }
    }
}
