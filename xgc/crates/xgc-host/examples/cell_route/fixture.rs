//! 16 × 16 个原生世界文件。每块道路有独立的碰撞体和实体身份，地标分布让出十字路口。
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use xgc_world::{
    GlobalTransform, Material, MeshRenderer, PhysicsBody, Transform, World, WorldCell,
};

pub const SIDE: i32 = 16;
pub const COUNT: u64 = 128;
pub const HOME: WorldCell = WorldCell { x: 781, z: -782 };

#[derive(Serialize, Deserialize)]
pub struct Entry {
    pub cell: WorldCell,
    pub first: u64,
    pub file: PathBuf,
    pub bytes: u64,
    pub digest: String,
}

pub fn make(root: &Path, offset: f32) {
    std::fs::create_dir(root).unwrap();
    let mut index = Vec::new();
    for z in 0..SIDE {
        for x in 0..SIDE {
            let cell = WorldCell {
                x: HOME.x + x,
                z: HOME.z + z,
            };
            let ordinal = (z * SIDE + x) as u64;
            let first = 1 + ordinal * COUNT;
            let mut world = World::new();
            world.reserve_entity_ids(first);
            let pose = Transform {
                position: [64., -0.5, 64.],
                scale: [128., 1., 128.],
                ..Default::default()
            };
            world.spawn((
                pose,
                GlobalTransform::from_local(&pose),
                MeshRenderer {
                    model: "builtin://cube".into(),
                },
                PhysicsBody {
                    kind: "static".into(),
                    shape: "cuboid".into(),
                    half_extents: [64., 0.5, 64.],
                    ..Default::default()
                },
            ));
            for j in 1..COUNT {
                let n = ordinal * COUNT + j;
                let model =
                    ["builtin://cube", "builtin://cylinder", "builtin://sphere"][(n % 3) as usize];
                let axis = |i: u64| {
                    4. + offset + 7.5 * (i % 16) as f32 + if i % 16 >= 8 { 7.5 } else { 0. }
                };
                let h = 1. + (n * 31 % 123) as f32 / 12.;
                let pose = Transform {
                    position: [axis(j), h / 2., axis((j / 16) * 2 + (n % 2))],
                    scale: [3., h, 3.],
                    ..Default::default()
                };
                let tint = 0.12 + (n * 43 % 67) as f32 / 100.;
                world.spawn((
                    pose,
                    GlobalTransform::from_local(&pose),
                    MeshRenderer {
                        model: model.into(),
                    },
                    Material {
                        base_color: [tint, 0.4, 1. - tint, 1.],
                        roughness: tint,
                        roughness_override: true,
                        ..Default::default()
                    },
                ));
            }
            let file = PathBuf::from(format!("{x}-{z}.json"));
            let mut data = world.world_data();
            let road = data
                .entities
                .iter_mut()
                .find(|r| r.id.raw() == first)
                .unwrap();
            road.components
                .push(xgc_world::ComponentData::from_component(&Material {
                    base_color: [0.27, 0.32, 0.22, 1.],
                    ..Default::default()
                }));
            let bytes = xgc_store::save_world_with_bytes(&root.join(&file), &data).unwrap();
            index.push(Entry {
                cell,
                first,
                file,
                bytes: bytes.len() as u64,
                digest: xgc_asset::content_digest(&bytes),
            });
        }
    }
    let bytes = serde_json::to_vec(&index).unwrap();
    std::fs::write(root.join("fixture.json"), &bytes).unwrap();
    println!(
        "{} {} {}",
        index.len(),
        index.iter().map(|r| r.bytes).sum::<u64>(),
        xgc_asset::content_digest(&bytes)
    );
}

pub fn route() -> Vec<[i32; 2]> {
    let mut p = [192_i32, 192];
    let mut steps = vec![p];
    for target in [
        [1856, 192],
        [1856, 704],
        [192, 704],
        [192, 1344],
        [1856, 1344],
        [1856, 1856],
        [192, 1856],
        [192, 192],
    ] {
        while p != target {
            for i in 0..2 {
                p[i] += (target[i] - p[i]).signum();
            }
            steps.push(p);
        }
    }
    steps
}
