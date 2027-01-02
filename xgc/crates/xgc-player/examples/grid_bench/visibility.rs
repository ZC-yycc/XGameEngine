//! 转向场景逐像素几何对照。只在独立读回时启用，不查询级联矩阵、投影分辨率或深度图。
//! 只支持本样例中不透明且凸的内置刚体。光线向外时跳过接收体自身，背面另记。
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use xgc_render::{builtin_mesh, camera_view_projection_with_eye, invert, model_matrix, Mat4};
use xgc_world::{GlobalTransform, MeshRenderer, World};

#[path = "visibility/scan.rs"]
pub(crate) mod scan;

type V = [f64; 3];

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross([x, y, z]: V, [a, b, c]: V) -> V {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn transform(m: &Mat4, p: V, w: f64) -> V {
    let row = |i| dot([m[i], m[4 + i], m[8 + i]].map(f64::from), p) + w * f64::from(m[12 + i]);
    let div = if w == 0. { 1. } else { row(3) };
    std::array::from_fn(|i| row(i) / div)
}

#[derive(Clone, Copy)]
struct Ray {
    origin: V,
    dir: V,
}

impl Ray {
    fn local(self, inverse: &Mat4) -> Self {
        Self {
            origin: transform(inverse, self.origin, 1.),
            dir: transform(inverse, self.dir, 0.),
        }
    }

    fn at(self, t: f64) -> V {
        std::array::from_fn(|i| self.origin[i] + t * self.dir[i])
    }

    fn intersects(self, bounds: &Bounds, limit: f64) -> bool {
        let (mut near, mut far) = (0_f64, limit);
        for i in 0..3 {
            let a = bounds.min[i] - self.origin[i];
            let b = bounds.max[i] - self.origin[i];
            if self.dir[i] == 0. {
                if a > 0. || b < 0. {
                    return false;
                }
                continue;
            }
            let (p, q) = (a / self.dir[i], b / self.dir[i]);
            near = near.max(p.min(q));
            far = far.min(p.max(q));
            if near > far {
                return false;
            }
        }
        true
    }

    // 变换到模型坐标后不归一化方向，距离参数可以跨实例直接比较。
    fn triangle(self, tri: &[V; 3]) -> Option<(f64, V)> {
        let [a, b, c] = *tri;
        let u = sub(b, a);
        let v = sub(c, a);
        let p = cross(self.dir, v);
        let det = dot(u, p);
        if det.abs() < 1e-12 {
            return None;
        }
        let d = sub(self.origin, a);
        let s = dot(d, p) / det;
        if !(0.0..=1.).contains(&s) {
            return None;
        }
        let q = cross(d, u);
        let r = dot(self.dir, q) / det;
        if r < 0. || s + r > 1. {
            return None;
        }
        let t = dot(v, q) / det;
        (t > 1e-7).then_some((t, cross(u, v)))
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min: V,
    max: V,
}

impl Bounds {
    fn points(points: impl IntoIterator<Item = V>) -> Self {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for p in points {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        Self { min, max }
    }
}

struct Node {
    bounds: Bounds,
    next: usize,
    leaf: std::ops::Range<usize>,
}

// 同一棵树的连续节点存放子树。整块未命中时直接跳到 next。
struct Tree<T> {
    items: Vec<(Bounds, T)>,
    nodes: Vec<Node>,
}

impl<T> Tree<T> {
    fn new(items: Vec<(Bounds, T)>) -> Self {
        let mut tree = Self {
            nodes: Vec::new(),
            items,
        };
        tree.build(0, tree.items.len());
        tree
    }

    fn build(&mut self, start: usize, end: usize) {
        let slice = &mut self.items[start..end];
        let bounds = Bounds::points(slice.iter().flat_map(|(b, _)| [b.min, b.max]));
        let node = self.nodes.len();
        self.nodes.push(Node {
            bounds,
            next: node + 1,
            leaf: start..end,
        });
        if slice.len() > 6 {
            let size = sub(bounds.max, bounds.min);
            let axis = (0..3).max_by(|&a, &b| size[a].total_cmp(&size[b])).unwrap();
            let center = |b: &Bounds| b.min[axis] + b.max[axis];
            let half = slice.len() / 2;
            slice.select_nth_unstable_by(half, |a, b| center(&a.0).total_cmp(&center(&b.0)));
            self.build(start, start + half);
            self.build(start + half, end);
            self.nodes[node].next = self.nodes.len();
            self.nodes[node].leaf = 0..0;
        }
    }

    fn visit(&self, ray: Ray, limit: &mut f64, mut f: impl FnMut(usize, &T, &mut f64)) {
        let mut pos = 0;
        while pos < self.nodes.len() {
            let node = &self.nodes[pos];
            if !ray.intersects(&node.bounds, *limit) {
                pos = node.next;
                continue;
            }
            for id in node.leaf.clone() {
                let (bounds, item) = &self.items[id];
                if ray.intersects(bounds, *limit) {
                    f(id, item, limit);
                }
            }
            pos += 1;
        }
    }
}

struct Body {
    entity: u64,
    center: [f32; 3],
    inverse: Mat4,
    model: usize,
    wall: bool,
}

fn objects(world: &World) -> Tree<Body> {
    let mut items = Vec::new();
    world.for_each2::<GlobalTransform, MeshRenderer>(|key, tr, mesh| {
        let model = super::MODELS.iter().position(|s| *s == mesh.model).unwrap();
        let m = model_matrix(tr);
        let inverse = invert(m).unwrap();
        let extent = std::array::from_fn::<_, 3, _>(|i| {
            f64::from(m[i].abs() + m[i + 4].abs() + m[i + 8].abs()) * 0.5 + 0.0001
        });
        let p = tr.position.map(f64::from);
        let bounds = Bounds {
            min: sub(p, extent),
            max: std::array::from_fn(|i| p[i] + extent[i]),
        };
        items.push((
            bounds,
            Body {
                entity: world.entity(key).unwrap().raw(),
                center: tr.position,
                inverse,
                model,
                wall: tr.scale[0] > 1.,
            },
        ));
    });
    Tree::new(items)
}

type MeshTree = Tree<[V; 3]>;

fn meshes() -> [MeshTree; 3] {
    super::MODELS.map(|s| {
        let mesh = builtin_mesh(s).unwrap();
        Tree::new(
            mesh.indices
                .chunks_exact(3)
                .map(|idx| {
                    let tri =
                        std::array::from_fn(|i| mesh.positions[idx[i] as usize].map(f64::from));
                    (Bounds::points(tri), tri)
                })
                .collect(),
        )
    })
}

fn hit(
    ray: Ray,
    scene: &Tree<Body>,
    models: &[MeshTree],
    skip: Option<usize>,
) -> Option<(usize, f64, V)> {
    let mut nearest = None;
    let mut distance = f64::INFINITY;
    scene.visit(ray, &mut distance, |id, body, best| {
        if skip == Some(id) {
            return;
        }
        let local = ray.local(&body.inverse);
        models[body.model].visit(local, best, |_, tri, limit| {
            if let Some((t, normal)) = local.triangle(tri) {
                if t < *limit {
                    *limit = t;
                    nearest = Some((id, t, normal));
                }
            }
        });
    });
    nearest
}

fn classify(ray: Ray, scene: &Tree<Body>, models: &[MeshTree], light: V) -> usize {
    let Some((id, t, normal)) = hit(ray, scene, models, None) else {
        return 5;
    };
    let receiver = &scene.items[id].1;
    // 凸体的入射面朝向眼睛。用同一个局部空间求光线与几何法线的夹角，忽略法线贴图。
    let eye = transform(&receiver.inverse, ray.dir, 0.);
    let sun = transform(&receiver.inverse, light, 0.);
    if dot(normal, eye) * dot(normal, sun) >= 0. {
        return 4;
    }
    let shadow = Ray {
        origin: ray.at(t),
        dir: light,
    };
    let lit = hit(shadow, scene, models, Some(id)).is_none();
    2 * usize::from(!receiver.wall) + usize::from(lit)
}

// 只对中心在接影墙上的变化像素做额外采样。前 17 档为同一墙面被挡 0..=16 次，
// 第 18 档有样点落到前景、背面或背景，不能将其归结为墙面本身的误差。
fn wall_coverage(mut sample: impl FnMut(f64, f64) -> usize) -> usize {
    let mut shaded = 0;
    let mut boundary = false;
    for j in 0..4 {
        for i in 0..4 {
            match sample((2 * i + 1) as f64 / 8., (2 * j + 1) as f64 / 8.) {
                0 => shaded += 1,
                1 => {}
                _ => boundary = true,
            }
        }
    }
    if boundary {
        17
    } else {
        shaded
    }
}

pub(super) struct Visibility {
    models: [MeshTree; 3],
    previous: PathBuf,
    out: BufWriter<File>,
}

impl Visibility {
    pub(super) fn new(dir: &Path, previous: PathBuf) -> Self {
        Self {
            models: meshes(),
            previous,
            out: BufWriter::new(File::create_new(dir.join("visibility.jsonl")).unwrap()),
        }
    }

    /// 是否有中心和 16 个子样点均未受挡、但变暗的墙面需要检查设备深度。
    pub(super) fn record(&mut self, step: usize, world: &World, rgba: &[u8]) -> bool {
        const W: usize = 1920;
        const H: usize = 1080;
        let old = std::fs::read(self.previous.join(format!("turn-{step}.rgba"))).unwrap();
        assert_eq!(old.len(), W * H * 4);
        assert_eq!(rgba.len(), old.len());
        let (matrix, center) = camera_view_projection_with_eye(world, W as u32, H as u32).unwrap();
        let inverse = invert(matrix).unwrap();
        let origin = center.map(f64::from);
        let lights = &world.environment().lights;
        assert_eq!(lights.len(), 1);
        assert!(lights[0].casts_shadow);
        let light = lights[0].direction.map(|x| -f64::from(x));
        let mut counts = [[0u64; 3]; 6];
        let mut energy = counts;
        let mut wall_counts = [[[0u64; 18]; 3]; 2];
        let mut wall_energy = wall_counts;
        let mut clear_wall = Vec::new();
        let mut largest = None;
        let mut peak = 0u8;
        let mut scene = None;
        for (pixel, (a, b)) in old.chunks_exact(4).zip(rgba.chunks_exact(4)).enumerate() {
            if a == b {
                continue;
            }
            assert_eq!(a[3], b[3]);
            let x = pixel % W;
            let y = pixel / W;
            let bodies = scene.get_or_insert_with(|| objects(world));
            let ray_at = |u: f64, v: f64| {
                let clip = [
                    2. * (x as f64 + u) / W as f64 - 1.,
                    1. - 2. * (y as f64 + v) / H as f64,
                    0.5,
                ];
                Ray {
                    origin,
                    dir: sub(transform(&inverse, clip, 1.), origin),
                }
            };
            let query = |u, v| classify(ray_at(u, v), bodies, &self.models, light);
            let class = query(0.5, 0.5);
            let darker = (0..3).any(|c| b[c] < a[c]);
            let brighter = (0..3).any(|c| b[c] > a[c]);
            let kind = if darker && brighter {
                2
            } else {
                usize::from(brighter)
            };
            let mut total = 0;
            for channel in 0..3 {
                let delta = a[channel].abs_diff(b[channel]);
                total += u64::from(delta);
                if delta > peak {
                    peak = delta;
                    largest = Some([x, y, class, kind]);
                }
            }
            counts[class][kind] += 1;
            energy[class][kind] += total;
            if class < 2 {
                let bucket = wall_coverage(query);
                wall_counts[class][kind][bucket] += 1;
                wall_energy[class][kind][bucket] += total;
                if (class, kind, bucket) == (1, 0, 0) {
                    let ray = ray_at(0.5, 0.5);
                    let (_, distance, _) = hit(ray, bodies, &self.models, None).unwrap();
                    clear_wall.push(([x, y], ray.at(distance), total));
                }
            }
        }
        let record = serde_json::json!({
            "step":step, "counts":counts, "energy":energy, "largest":largest, "peak":peak,
            "wall_counts":wall_counts, "wall_energy":wall_energy, "clear_wall":clear_wall,
            "view_proj":matrix,
        });
        writeln!(self.out, "{record}").unwrap();
        self.out.flush().unwrap();
        !clear_wall.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(world: &mut World, position: [f32; 3], scale: [f32; 3], model: usize) {
        world.spawn((
            GlobalTransform {
                position,
                scale,
                ..Default::default()
            },
            MeshRenderer {
                model: super::super::MODELS[model].into(),
            },
        ));
    }

    #[test]
    fn camera_and_sun_rays_distinguish_visible_and_occluded_receivers() {
        let models = meshes();
        let ray = Ray {
            origin: [0., 0., 4.],
            dir: [0., 0., -1.],
        };
        for model in 0..3 {
            let mut world = World::new();
            place(&mut world, [0., 0., -0.5], [6., 6., 1.], 0);
            place(&mut world, [1., 0., 2.], [0.6; 3], model);
            let scene = objects(&world);
            assert_eq!(classify(ray, &scene, &models, [0.5, 0., 1.]), 0);
            assert_eq!(classify(ray, &scene, &models, [-0.5, 0., 1.]), 1);
            assert_eq!(classify(ray, &scene, &models, [0., 0., -1.]), 4);
            let front = Ray {
                origin: [1.01, 0.01, 4.],
                ..ray
            };
            assert_eq!(classify(front, &scene, &models, [0., 0., 1.]), 3);
            let miss = Ray {
                origin: [8., 0., 4.],
                ..ray
            };
            assert_eq!(classify(miss, &scene, &models, [0., 0., 1.]), 5);
        }
    }

    #[test]
    fn wall_samples_separate_partial_shadow_and_object_boundaries() {
        let mut positions = Vec::new();
        let partial = wall_coverage(|x, y| {
            positions.push((x, y));
            usize::from(x >= 0.5 || y >= 0.75)
        });
        assert_eq!(partial, 6);
        assert_eq!(positions.len(), 16);
        assert_eq!(positions[0], (0.125, 0.125));
        assert_eq!(positions[15], (0.875, 0.875));
        assert_eq!(wall_coverage(|_, _| 0), 16);
        assert_eq!(wall_coverage(|_, _| 1), 0);
        for other in 2..6 {
            assert_eq!(
                wall_coverage(|x, y| if x + y > 1.6 { other } else { 1 }),
                17
            );
        }
    }

    #[test]
    fn accelerated_intersections_match_direct_triangle_search() {
        let mut world = World::new();
        for i in 0..15 {
            place(
                &mut world,
                [(i % 5) as f32 - 2., (i / 5) as f32 - 1., 0.],
                [0.8, 0.7, 0.6],
                i % 3,
            );
        }
        let models = meshes();
        let scene = objects(&world);
        let mut hits = 0;
        for i in 0..256 {
            let ray = Ray {
                origin: [0., 0., 4.],
                dir: [
                    (i % 16) as f64 * 0.31 - 2.32,
                    (i / 16) as f64 * 0.19 - 1.4,
                    -4.,
                ],
            };
            let mut closest = f64::INFINITY;
            for (_, body) in &scene.items {
                let local = ray.local(&body.inverse);
                for (_, tri) in &models[body.model].items {
                    if let Some((t, _)) = local.triangle(tri) {
                        closest = closest.min(t);
                    }
                }
            }
            let actual = hit(ray, &scene, &models, None);
            hits += usize::from(actual.is_some());
            assert_eq!(actual.map_or(f64::INFINITY, |p| p.1), closest);
        }
        assert!(hits > 0 && hits < 256);
    }
}
