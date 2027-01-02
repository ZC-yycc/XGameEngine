//! 只复核已留档的墙面交点。先在真实相邻帧判定可见表面，再从光源侧反查第四级纹素。
//! 保留几何命中与设备深度两套独立读数，不能用几何分类代替着色器的比较结果。
use super::{hit, meshes, objects, sub, transform, Body, Mat4, MeshTree, Ray, Tree, World, V};
use serde_json::{json, Value};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use xgc_render::{camera_view_projection_with_eye, invert, RigidFrameProbe};

struct Point {
    world: V,
    pixels: [[usize; 2]; 3],
}

pub(crate) struct Scan {
    rows: Vec<Vec<Point>>,
    models: [MeshTree; 3],
    scene: Option<Tree<Body>>,
    out: BufWriter<std::fs::File>,
    peak_file: Option<BufWriter<std::fs::File>>,
    tracked: Option<(u64, V)>,
}

fn color(rgba: &[u8], [x, y]: [usize; 2]) -> &[u8] {
    assert!(x < 1920 && y < 1080);
    let j = (y * 1920 + x) * 4;
    &rgba[j..j + 3]
}

fn texel_ray(inverse: &Mat4, size: usize, [x, y]: [usize; 2]) -> Ray {
    let u = (2 * x + 1) as f64 / size as f64 - 1.;
    let v = 1. - (2 * y + 1) as f64 / size as f64;
    let origin = transform(inverse, [u, v, 0.], 1.);
    Ray {
        origin,
        dir: sub(transform(inverse, [u, v, 1.], 1.), origin),
    }
}

fn neighbors(light: &Mat4, size: usize, world: V) -> [[usize; 2]; 4] {
    let [x, y, z] = transform(light, world, 1.);
    assert!(x.abs() <= 1. && y.abs() <= 1. && (0.0..=1.).contains(&z));
    let start = |v: f64| ((v + 1.) * size as f64 * 0.5 - 0.5).floor() as isize;
    let index = |i: isize| i.clamp(0, size as isize - 1) as usize;
    std::array::from_fn(|j| {
        [
            index(start(x) + (j % 2) as isize),
            index(start(-y) + (j / 2) as isize),
        ]
    })
}

impl Scan {
    pub(crate) fn open(dir: &Path, source: PathBuf, n: usize) -> Self {
        let data = std::fs::read_to_string(source).unwrap();
        let mut records = data
            .lines()
            .map(|s| serde_json::from_str::<Value>(s).unwrap());
        let header = records.next().unwrap();
        assert_eq!(header["layout"], "turn");
        assert_eq!(
            header["plan"]
                .as_str()
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap(),
            n.to_string()
        );
        let rows: Vec<Vec<_>> = records
            .enumerate()
            .map(|(step, row)| {
                assert_eq!(row["step"], step);
                row["points"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|sample| {
                        assert_eq!(sample["samples"].as_array().unwrap().len(), 3);
                        Point {
                            world: serde_json::from_value(sample["world"].clone()).unwrap(),
                            pixels: std::array::from_fn(|k| {
                                std::array::from_fn(|i| {
                                    sample["samples"][k][i].as_u64().unwrap() as usize
                                })
                            }),
                        }
                    })
                    .collect()
            })
            .collect();
        assert_eq!(rows.len(), 240);
        assert!(rows[0].is_empty() && rows[239].is_empty());
        Self {
            rows,
            models: meshes(),
            scene: None,
            out: BufWriter::new(std::fs::File::create_new(dir.join("scan.jsonl")).unwrap()),
            peak_file: (n == 32768).then(|| {
                BufWriter::new(std::fs::File::create_new(dir.join("peak.jsonl")).unwrap())
            }),
            tracked: None,
        }
    }

    pub(crate) fn needs_depth(&self, step: usize) -> bool {
        !self.rows[step].is_empty()
    }

    fn first(&self, ray: Ray, light: Option<&Mat4>) -> Value {
        let scene = self.scene.as_ref().unwrap();
        let Some((index, distance, _)) = hit(ray, scene, &self.models, None) else {
            return Value::Null;
        };
        let body = &scene.items[index].1;
        let position = ray.at(distance);
        let depth = light.map(|matrix| transform(matrix, position, 1.)[2]);
        json!({"id":body.entity, "model":body.model, "wall":body.wall,
              "center":body.center, "position":position, "depth":depth})
    }

    pub(crate) fn inspect(&mut self, step: usize, world: &World, rgba: &[u8]) {
        self.scene = None;
        let range = step.saturating_sub(1)..=(step + 1).min(239);
        if !range.clone().any(|i| self.needs_depth(i)) {
            return;
        }
        self.scene = Some(objects(world));
        let (matrix, eye) = camera_view_projection_with_eye(world, 1920, 1080).unwrap();
        let inverse = invert(matrix).unwrap();
        let origin = eye.map(f64::from);
        let mut views = Vec::new();
        for source in range {
            for p in &self.rows[source] {
                let xy = p.pixels[step + 1 - source];
                let clip = [
                    (2 * xy[0] + 1) as f64 / 1920. - 1.,
                    1. - (2 * xy[1] + 1) as f64 / 1080.,
                    0.5,
                ];
                let ray = Ray {
                    origin,
                    dir: sub(transform(&inverse, clip, 1.), origin),
                };
                views.push(json!({"source":source, "xy":xy, "rgb":color(rgba, xy),
                                 "hit":self.first(ray, None)}));
            }
        }
        writeln!(
            self.out,
            "{}",
            json!({"step":step, "camera":matrix, "views":views})
        )
        .unwrap();
    }

    // 相位零的峰值在左上为原点的 (1395,163)。同时跟踪固定屏幕像素和初次命中的模型局部点。
    pub(crate) fn peak(
        &mut self,
        phase: usize,
        world: &World,
        planes: &RigidFrameProbe,
        rgba: &[u8],
    ) {
        let size = planes.shadow_size as usize;
        if size == 1024 {
            self.scene = Some(objects(world));
        }
        let scene = self.scene.as_ref().unwrap();
        let (camera, eye) = camera_view_projection_with_eye(world, 1920, 1080).unwrap();
        let inverse = invert(camera).unwrap();
        let origin = eye.map(f64::from);
        let sight = |[x, y]: [usize; 2]| {
            let clip = [
                (2 * x + 1) as f64 / 1920. - 1.,
                1. - (2 * y + 1) as f64 / 1080.,
                0.5,
            ];
            Ray {
                origin,
                dir: sub(transform(&inverse, clip, 1.), origin),
            }
        };
        let at = [1395, 163];
        if self.tracked.is_none() {
            assert_eq!((phase, size), (0, 1024));
            let ray = sight(at);
            let (index, distance, _) = hit(ray, scene, &self.models, None).unwrap();
            let body = &scene.items[index].1;
            self.tracked = Some((body.entity, transform(&body.inverse, ray.at(distance), 1.)));
        }
        let (id, local) = self.tracked.unwrap();
        let body = &scene.items.iter().find(|(_, b)| b.entity == id).unwrap().1;
        let position = transform(&invert(body.inverse).unwrap(), local, 1.);
        let screen = transform(&camera, position, 1.);
        let pixel = [
            ((screen[0] + 1.) * 960.).floor() as usize,
            ((1. - screen[1]) * 540.).floor() as usize,
        ];
        let value =
            |j: usize| f32::from_le_bytes(planes.frame[4 * j..4 * j + 4].try_into().unwrap());
        let mut samples = Vec::new();
        for xy in [at, pixel] {
            let ray = sight(xy);
            let mut layers = Vec::new();
            if let Some((_, distance, _)) = hit(ray, scene, &self.models, None) {
                let point = ray.at(distance);
                for level in 0..4 {
                    let m = std::array::from_fn(|j| value(64 + 16 * level + j));
                    let [x, y, z] = transform(&m, point, 1.);
                    if x.abs() > 1. || y.abs() > 1. || !(0.0..=1.).contains(&z) {
                        continue;
                    }
                    let inv = invert(m).unwrap();
                    let taps = neighbors(&m, size, point).map(|uv| {
                        let j = (level * size + uv[1]) * size + uv[0];
                        let depth =
                            f32::from_le_bytes(planes.depth[4 * j..4 * j + 4].try_into().unwrap());
                        let beam = texel_ray(&inv, size, uv);
                        json!({"uv":uv,"depth":depth,"hit":self.first(beam,Some(&m))})
                    });
                    layers.push(json!({"level":level,"taps":taps}));
                }
            }
            let status = super::classify(ray, scene, &self.models, [-0.38, 0.26, 1.]);
            samples.push(json!({"xy":xy,"rgb":color(rgba,xy),"hit":self.first(ray,None),"class":status,"layers":layers}));
        }
        let record = json!({"phase":phase,"size":size,"subject":id,"local":local,"position":position,
                           "frame":&planes.frame[..576],"pixels":xgc_asset::content_digest(rgba),"samples":samples});
        let dst = self.peak_file.as_mut().unwrap();
        writeln!(dst, "{record}").unwrap();
        dst.flush().unwrap();
    }

    pub(crate) fn depth(&mut self, step: usize, planes: &RigidFrameProbe, rgba: &[u8]) {
        let size = planes.shadow_size as usize;
        let matrix = std::array::from_fn(|j| {
            let k = (64 + 3 * 16 + j) * 4;
            f32::from_le_bytes(planes.frame[k..k + 4].try_into().unwrap())
        });
        let inverse = invert(matrix).unwrap();
        let mut points = Vec::new();
        for p in &self.rows[step] {
            let xy = p.pixels[1];
            let taps = neighbors(&matrix, size, p.world).map(|uv| {
                let k = ((3 * size + uv[1]) * size + uv[0]) * 4;
                let value = f32::from_le_bytes(planes.depth[k..k + 4].try_into().unwrap());
                let ray = texel_ray(&inverse, size, uv);
                json!({"uv":uv, "depth":value, "hit":self.first(ray, Some(&matrix))})
            });
            points.push(json!({"xy":xy, "rgb":color(rgba, xy), "taps":taps}));
        }
        let row = json!({"step":step,"size":size, "frame":&planes.frame[..576],
            "casters":xgc_asset::content_digest(&planes.casters),
            "instances":xgc_asset::content_digest(&planes.instances),
            "pixels":xgc_asset::content_digest(rgba), "points":points});
        writeln!(self.out, "{row}").unwrap();
        self.out.flush().unwrap();
    }
}

#[test]
fn texel_centers_follow_light_and_texture_axes() {
    let identity = std::array::from_fn(|i| if i % 5 == 0 { 1. } else { 0. });
    assert_eq!(
        neighbors(&identity, 4, [0., 0., 0.5]),
        [[1, 1], [2, 1], [1, 2], [2, 2]]
    );
    assert_eq!(neighbors(&identity, 4, [-1., -1., 1.]), [[0, 3]; 4]);
    let ray = texel_ray(&identity, 4, [1, 2]);
    assert_eq!(ray.origin, [-0.25, -0.25, 0.]);
    assert_eq!(ray.at(1.), [-0.25, -0.25, 1.]);
}
