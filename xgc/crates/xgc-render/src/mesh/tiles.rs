//! 实测同一经纬网的三角形遍历顺序。各档保留全部接缝、极点和三角形绕向。
use super::Mesh;
use crate::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use std::io::Write;
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, SceneLight, World,
};

const ORDERS: [[usize; 2]; 5] = [[32, 1], [4, 4], [8, 4], [8, 8], [16, 4]];

fn ordered(width: usize, height: usize) -> Vec<u32> {
    let mut result = Vec::new();
    for top in (0..24).step_by(height) {
        for left in (0..32).step_by(width) {
            for row in top..top + height {
                for col in left..left + width {
                    let a = (row * 33 + col) as u32;
                    result.extend([a, a + 1, a + 33, a + 1, a + 34, a + 33]);
                }
            }
        }
    }
    result
}

#[test]
fn sphere_traversal_keeps_every_oriented_triangle_and_seam() {
    fn triangles(input: &[u32]) -> Vec<[u32; 3]> {
        assert_eq!(input.len(), 4608);
        let mut records: Vec<_> = input.chunks_exact(3).map(|v| [v[0], v[1], v[2]]).collect();
        records.sort_unstable();
        records
    }
    let sphere = Mesh::sphere();
    let original = triangles(&ordered(32, 1));
    // 逐个比较完整经纬网，只有两个端点位置完全相同的面可省。
    let tiled = ordered(4, 4);
    let mut retained = Vec::new();
    let mut removed = 0;
    for triangle in tiled.chunks_exact(3) {
        let [a, b, c] =
            [triangle[0], triangle[1], triangle[2]].map(|i| sphere.positions[i as usize]);
        if a == b || b == c || c == a {
            assert_eq!(a, [0.0, 0.5, 0.0]);
            assert_eq!(a, b);
            removed += 1;
        } else {
            retained.extend_from_slice(triangle);
        }
    }
    assert_eq!(removed, 32);
    assert_eq!(sphere.indices, retained);
    assert_eq!(sphere.indices.len(), 1504 * 3);
    assert_eq!(sphere.positions.len(), 825);
    assert_eq!(sphere.normals.len(), 825);
    for r in 0..25 {
        assert_eq!(sphere.uvs[r * 33][0], 0.);
        assert_eq!(sphere.uvs[r * 33 + 32][0], 1.);
    }
    for [width, height] in ORDERS {
        assert_eq!(triangles(&ordered(width, height)), original);
    }
}

#[test]
#[ignore = "需要 Release、Vulkan 和独占 Measure，采集 XGC_TILE_OUT"]
fn measure_sphere_orders() {
    if cfg!(debug_assertions) {
        panic!("需要 Release");
    }
    let out = std::path::PathBuf::from(std::env::var_os("XGC_TILE_OUT").unwrap());
    std::fs::create_dir(&out).unwrap();
    let mut log = std::fs::File::create_new(out.join("timings.jsonl")).unwrap();
    let mut gpu = GpuContext::headless_with_timestamps().unwrap();
    assert_eq!(gpu.adapter_info().backend, wgpu::Backend::Vulkan);
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        ambient: [0.1; 3],
        lights: vec![SceneLight {
            casts_shadow: true,
            shadow_resolution: 1024,
            ..SceneLight::directional("sun", [0.38, -0.26, -1.], [1.; 3], 2.)
        }],
    });
    world.spawn((
        GlobalTransform::default(),
        Camera {
            active: true,
            fov_y_deg: 60.,
            near: 0.5,
            far: 132.,
        },
    ));
    let mut objects = Vec::new();
    for i in 0..8192 {
        objects.push(world.spawn((
            GlobalTransform {
                position: [(i % 128) as f32 - 63.5, (i / 128) as f32 - 31.5, -76.],
                scale: [0.86, 0.74, 0.93],
                ..Default::default()
            },
            MeshRenderer {
                model: "tile-sphere".into(),
            },
            Material {
                base_color: [0.15 + (i % 5) as f32 * 0.18, 0.4, 0.8, 1.],
                ..Default::default()
            },
        )));
    }
    let resource = gpu
        .create_resource(&ResourceDesc::texture2d(
            "tiles",
            "rgba8unorm",
            1280,
            720,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let target = resource.as_texture().unwrap();
    // 遍历顺序实验保留整个经纬网，每组都包含北极退化面。
    let mut source = Mesh::sphere();
    source.indices = ordered(4, 4);
    writeln!(
        log,
        "{}",
        serde_json::json!({"device":format!("{:?}",gpu.adapter_info()),"count":objects.len(),
        "vertices":source.positions.len(),"indices":source.indices.len(),"orders":ORDERS})
    )
    .unwrap();
    for round in 0..5 {
        for turn in 0..5 {
            let [width, height] = ORDERS[(turn + round * 2) % 5];
            let mut sphere = source.clone();
            sphere.indices = ordered(width, height);
            let mut meshes = MeshCache::new(".");
            assert!(meshes.insert_prefetched("tile-sphere", sphere));
            let mut renderer = Renderer::new(meshes);
            renderer.set_sample_count(1);
            let mut work = vec![];
            for frame in 0..52 {
                if frame == 12 {
                    gpu.begin_pass_timings(240).unwrap();
                }
                for (i, &key) in objects.iter().enumerate() {
                    let tr = world.get_mut::<GlobalTransform>(key).unwrap();
                    let (s, c) = (frame as f32 * 0.041 + (i % 47) as f32 * 0.23).sin_cos();
                    tr.rotation = [0., s, 0., c];
                    tr.position[2] = -76. + 0.6 * c;
                }
                let stats = renderer.render(&gpu, target, &world).unwrap();
                gpu.device().poll(wgpu::Maintain::Wait);
                assert_eq!(
                    (stats.draws, stats.draw_calls, stats.culled_instances),
                    (8192, 1, 0)
                );
                assert_eq!(stats.directional_shadow_passes, 4);
                if frame >= 12 {
                    work.push([
                        stats.directional_shadow_draw_calls,
                        stats.culled_shadow_instances,
                    ]);
                }
                if [11, 31, 51].contains(&frame) {
                    let data = gpu.read_texture_rgba8(target, 1280, 720).unwrap();
                    std::fs::write(out.join(format!("{round}-{turn}-{frame}.rgba")), data).unwrap();
                }
            }
            let passes = gpu.finish_pass_timings().unwrap();
            assert_eq!(passes.len(), 240);
            let mut times = Vec::new();
            for group in passes.chunks_exact(6) {
                assert!(group[..4].iter().all(|p| p.label == "xgc-shadow-pass"));
                assert_eq!(group[4].label, "xgc-instanced-pass");
                assert_eq!(group[5].label, "xgc-tone-map-pass");
                let span = (group.iter().map(|p| p.end).max().unwrap()
                    - group.iter().map(|p| p.start).min().unwrap())
                .as_nanos() as u64;
                let ns: [u64; 6] =
                    std::array::from_fn(|i| (group[i].end - group[i].start).as_nanos() as u64);
                times.push((span, ns));
            }
            writeln!(log, "{}",serde_json::json!({"round":round,"turn":turn,"tile":[width,height],"work":work,"gpu":times})).unwrap();
        }
    }
}
