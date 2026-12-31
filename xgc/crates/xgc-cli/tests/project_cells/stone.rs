//! 生成带独立 UV 的原生 glTF 网格。旋转剖面按棱拆点，侧壁和檐口各自生成法线。
use serde_json::json;
use std::{f32::consts::TAU, path::Path};

#[derive(Default)]
struct Surface {
    points: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Surface {
    fn turn(&mut self, x: f32, z: f32, sides: u32, profile: &[(f32, f32)]) {
        for edge in profile.windows(2) {
            let [(r, y), (s, h)] = [edge[0], edge[1]];
            let height = (s - r).hypot(h - y);
            for j in 0..sides {
                let at = self.points.len() as u32;
                let angle = TAU / sides as f32;
                let width = 2. * (angle * 0.5).sin() * r.max(s);
                for i in j..=j + 1 {
                    let (sin, cos) = ((i % sides) as f32 * angle + 0.5 * angle).sin_cos();
                    for (radius, level, v) in [(r, y, height), (s, h, 0.)] {
                        self.points
                            .push([x + radius * cos, level, z + radius * sin]);
                        self.uv.push([width * (i - j) as f32 / 4., v / 4.]);
                    }
                }
                if s > 0. {
                    self.indices.extend([at, at + 1, at + 3]);
                }
                if r > 0. {
                    self.indices.extend([at, at + 3, at + 2]);
                }
            }
        }
    }

    fn write(&self, path: &Path) {
        let mut bin = Vec::new();
        for f in self.points.iter().flatten().chain(self.uv.iter().flatten()) {
            bin.extend(f.to_le_bytes());
        }
        for i in &self.indices {
            bin.extend(i.to_le_bytes());
        }
        let n = self.points.len();
        let low: [f32; 3] = std::array::from_fn(|i| {
            self.points
                .iter()
                .map(|p| p[i])
                .fold(f32::INFINITY, f32::min)
        });
        let high: [f32; 3] = std::array::from_fn(|i| {
            self.points
                .iter()
                .map(|p| p[i])
                .fold(f32::NEG_INFINITY, f32::max)
        });
        let mut doc = serde_json::to_vec(&json!({
            "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"indices":2}]}],
            "buffers":[{"byteLength":bin.len()}],
            "bufferViews":[{"buffer":0,"byteLength":12*n},
                {"buffer":0,"byteOffset":12*n,"byteLength":8*n},
                {"buffer":0,"byteOffset":20*n,"byteLength":4*self.indices.len()}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":n,"type":"VEC3","min":low,"max":high},
                {"bufferView":1,"componentType":5126,"count":n,"type":"VEC2"},
                {"bufferView":2,"componentType":5125,"count":self.indices.len(),"type":"SCALAR"}]
        })).unwrap();
        doc.resize(doc.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF".to_vec();
        glb.extend(2u32.to_le_bytes());
        glb.extend(((28 + doc.len() + bin.len()) as u32).to_le_bytes());
        for (kind, bytes) in [(b"JSON", doc), (b"BIN\0", bin)] {
            glb.extend((bytes.len() as u32).to_le_bytes());
            glb.extend(kind);
            glb.extend(bytes);
        }
        std::fs::write(path, glb).unwrap();
        println!(
            "{} 顶点 {} 三角形 {}",
            path.display(),
            n,
            self.indices.len() / 3
        );
    }
}

pub(super) fn build(resources: &Path) {
    let mut mesh = Surface::default();
    mesh.turn(
        0.,
        0.,
        8,
        &[
            (5.6, 0.),
            (5.6, 0.45),
            (5.1, 0.5),
            (5.1, 0.95),
            (4.7, 1.),
            (4.5, 5.6),
            (4.9, 5.8),
            (4.9, 6.1),
            (5.25, 6.25),
            (5.25, 6.6),
            (0., 6.6),
        ],
    );
    mesh.write(&resources.join("Tower.glb"));
    let mut mesh = Surface::default();
    for i in 0..8 {
        let (z, x) = (i as f32 * TAU / 8.).sin_cos();
        mesh.turn(
            x * 4.,
            z * 4.,
            6,
            &[
                (0.57, 6.6),
                (0.57, 7.),
                (0.38, 7.1),
                (0.35, 10.1),
                (0.62, 10.35),
                (0.62, 10.6),
            ],
        );
    }
    mesh.turn(
        0.,
        0.,
        8,
        &[
            (0., 10.6),
            (4.9, 10.6),
            (4.9, 11.05),
            (5.25, 11.18),
            (5.25, 11.4),
        ],
    );
    mesh.write(&resources.join("Gallery.glb"));
    for (name, rise) in [("Dome", 1.), ("Spire", 1.8)] {
        let mut roof = Surface::default();
        roof.turn(
            0.,
            0.,
            16,
            &[
                (0., 11.4),
                (5.6, 11.4),
                (5.6, 11.56),
                (4.7, 11.85),
                (4.4, 11.4 + 1.65 * rise),
                (3.7, 11.4 + 2.8 * rise),
                (2.4, 11.4 + 3.7 * rise),
                (0.55, 11.4 + 4.2 * rise),
                (0.55, 11.4 + 4.65 * rise),
                (0.21, 11.4 + 4.85 * rise),
                (0., 11.4 + 6.45 * rise),
            ],
        );
        roof.write(&resources.join(format!("{name}.glb")));
    }
    let mut mesh = Surface::default();
    mesh.turn(
        0.,
        0.,
        8,
        &[
            (0.75, 0.),
            (0.75, 0.24),
            (0.53, 0.35),
            (0.48, 1.65),
            (0.69, 1.72),
            (0.69, 1.93),
            (0., 1.93),
        ],
    );
    mesh.write(&resources.join("Post.glb"));
    let mut mesh = Surface::default();
    mesh.turn(
        0.,
        0.,
        8,
        &[
            (0.72, 1.93),
            (0.72, 2.01),
            (0.32, 2.28),
            (0.18, 2.52),
            (0., 2.68),
        ],
    );
    mesh.write(&resources.join("Cap.glb"));
}
