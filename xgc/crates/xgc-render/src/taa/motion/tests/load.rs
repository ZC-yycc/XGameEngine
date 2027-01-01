//! 64 组独立相位，每组 64 × 64 顶点，四级阴影。更新、提交与等 GPU 分开计。
use crate::{
    identity, translation, GpuContext, Mesh, MeshCache, MorphTargets, Renderer, ResourceDesc,
    ResourceUsage, SkinData, TaaSettings,
};
use std::{path::PathBuf, time::Instant};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, Morph, SceneEnvironment, SceneLight, Skeleton,
    SkeletonPose, World,
};

const N: usize = 64;
const SAMPLES: usize = 100;
const W: u32 = 1280;
const H: u32 = 720;

fn tube(skin: bool) -> Mesh {
    let mut points = Vec::new();
    let mut indices = Vec::new();
    let mut normals = Vec::new();
    let mut targets = Vec::new();
    let mut joints = Vec::new();
    for row in 0..N {
        let y = row as f32 / (N - 1) as f32 - 0.5;
        for col in 0..N {
            let (s, c) = (col as f32 * std::f32::consts::TAU / N as f32).sin_cos();
            points.push([0.31 * c, y, 0.31 * s]);
            normals.push([c, 0., s]);
            targets.push([0.24 * (y * 4.).sin(), 0., 0.]);
            joints.push([row as u16, (row + 1).min(N - 1) as u16, 0, 0]);
            if row + 1 < N {
                let a = (row * N + col) as u32;
                let b = (row * N + (col + 1) % N) as u32;
                indices.extend([a, a + N as u32, b, b, a + N as u32, b + N as u32]);
            }
        }
    }
    let mut mesh = Mesh::new(points, indices);
    mesh.normals = normals;
    if skin {
        mesh.skin = Some(SkinData {
            joint_nodes: (0..N).map(|i| i as _).collect(),
            joints,
            weights: vec![[0.75, 0.25, 0., 0.]; N * N],
            inverse_bind: vec![identity(); N],
        });
    } else {
        mesh.morph = Some(MorphTargets {
            names: vec!["bend".into()],
            positions: vec![targets],
            normals: vec![vec![[0.; 3]; N * N]],
            defaults: vec![0.],
        });
    }
    mesh
}

#[test]
#[ignore = "独占 GPU，对比大量形变顶点与独立骨骼运动"]
fn measure_actor_motion() {
    if cfg!(debug_assertions) {
        panic!("请用 Release 计时")
    }
    let folder = PathBuf::from(std::env::var_os("XGC_ACTOR_OUT").unwrap());
    std::fs::create_dir(&folder).unwrap();
    let skin = match std::env::var("XGC_ACTOR_KIND").unwrap().as_str() {
        "skin" => true,
        "morph" => false,
        _ => panic!("形变类型无效"),
    };
    let mut gpu = GpuContext::headless_with_timestamps().unwrap();
    assert_eq!(gpu.adapter_info().backend, wgpu::Backend::Vulkan);
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        ambient: [0.22; 3],
        lights: vec![SceneLight {
            casts_shadow: true,
            shadow_resolution: 512,
            ..SceneLight::directional("sun", [0.32, -0.57, -1.], [1.; 3], 2.)
        }],
    });
    world.spawn((
        GlobalTransform::default(),
        Camera {
            active: true,
            near: 0.25,
            far: 30.,
            fov_y_deg: 60.,
        },
    ));
    let mut actors = Vec::new();
    for i in 0..N {
        let tr = GlobalTransform {
            position: [
                (i % 8) as f32 * 1.6 - 5.6,
                (i / 8) as f32 * 1.1 - 3.85,
                -8.5,
            ],
            ..Default::default()
        };
        let model = MeshRenderer {
            model: "tube".into(),
        };
        actors.push(if skin {
            world.spawn((
                tr,
                model,
                Skeleton {
                    joint_count: N as _,
                },
                SkeletonPose {
                    matrices: String::new(),
                },
            ))
        } else {
            world.spawn((tr, model, Morph { weights: vec![0.5] }, Material::default()))
        });
    }
    let mut cache = MeshCache::new(".");
    let mesh = tube(skin);
    let work = [actors.len(), mesh.positions.len(), mesh.indices.len()];
    assert!(cache.insert_prefetched("tube", mesh));
    let mut renderer = Renderer::new(cache);
    renderer.set_sample_count(1);
    renderer.set_taa(TaaSettings {
        enabled: true,
        ..Default::default()
    });
    let resource = gpu
        .create_resource(&ResourceDesc::texture2d(
            "actors",
            "rgba8unorm",
            W,
            H,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let target = resource.as_texture().unwrap();
    let trace = std::env::var_os("XGC_ACTOR_TRACE").is_some();
    let mut detail = Vec::new();
    let mut rows = Vec::new();
    for f in 0..24 + SAMPLES {
        if f == 24 {
            gpu.begin_pass_timings((SAMPLES * 10) as u32).unwrap();
        }
        if trace {
            crate::gpu_mesh::trace::begin();
        }
        let start = Instant::now();
        for (i, &key) in actors.iter().enumerate() {
            let phase = f as f32 * 0.085 + i as f32 * 0.7;
            if skin {
                let bones: Vec<_> = (0..N)
                    .map(|j| translation(0.18 * (phase + 0.07 * j as f32).sin(), 0., 0.))
                    .collect();
                world.get_mut::<SkeletonPose>(key).unwrap().matrices =
                    ron::to_string(&bones).unwrap();
            } else {
                world.get_mut::<Morph>(key).unwrap().weights[0] = 0.5 + 0.45 * phase.sin();
            }
        }
        let updated = start.elapsed().as_nanos();
        if trace {
            renderer.begin_cpu_markers();
            crate::gpu_mesh::trace::phase(1);
        }
        let stats = renderer.render(&gpu, target, &world).unwrap();
        let submitted = start.elapsed().as_nanos();
        if trace {
            crate::gpu_mesh::trace::phase(7);
        }
        gpu.device().poll(wgpu::Maintain::Wait);
        let completed = start.elapsed().as_nanos();
        if trace {
            crate::gpu_mesh::trace::phase(8);
            let split = crate::gpu_mesh::trace::finish();
            let points = |marks: &[(&'static str, Instant)]| {
                marks
                    .iter()
                    .map(|&(k, t)| (k, (t - start).as_nanos()))
                    .collect::<Vec<_>>()
            };
            let main = points(renderer.end_cpu_markers());
            let shadow = points(renderer.shadow_cpu_markers());
            if f >= 24 {
                detail.push((split, main, shadow));
            }
        }
        assert_eq!(renderer.gpu_skin_mesh_count(), usize::from(skin));
        assert_eq!((stats.draws, stats.draw_calls), (N, N));
        assert_eq!(stats.directional_shadow_passes, 4);
        if f >= 24 {
            rows.push([
                updated,
                submitted,
                completed,
                stats.directional_shadow_draw_calls as u128,
            ]);
        }
    }
    let mut passes = std::collections::BTreeMap::<_, Vec<_>>::new();
    for stamp in gpu.finish_pass_timings().unwrap() {
        passes
            .entry(stamp.label)
            .or_default()
            .push((stamp.end - stamp.start).as_nanos());
    }
    let device = format!("{:?}", gpu.adapter_info());
    if trace {
        std::fs::write(
            folder.join("detail.json"),
            serde_json::to_vec(&detail).unwrap(),
        )
        .unwrap();
    }
    std::fs::write(
        folder.join("frames.json"),
        serde_json::json!({"skin":skin,"work":work,"device":device,"rows":rows,"passes":passes})
            .to_string(),
    )
    .unwrap();
    std::fs::write(
        folder.join("end.rgba"),
        gpu.read_texture_rgba8(target, W, H).unwrap(),
    )
    .unwrap();
    std::fs::write(
        folder.join("input.hdr"),
        renderer.read_scene_hdr(&gpu).unwrap(),
    )
    .unwrap();
}

/// 同一视口重复打开与关闭投影。每次变形都和同一帧从空缓存开始绘制的颜色比较。
#[test]
fn color_and_shadow_share_only_the_current_deformation() {
    let Ok(gpu) = GpuContext::headless() else {
        return;
    };
    let mut world = World::new();
    let id = world.spawn((
        GlobalTransform {
            position: [0., 0., -2.],
            ..Default::default()
        },
        MeshRenderer {
            model: "tube".into(),
        },
        Morph { weights: vec![0.] },
        Material::default(),
    ));
    world.spawn((
        GlobalTransform::default(),
        Camera {
            active: true,
            near: 0.25,
            far: 30.,
            fov_y_deg: 60.,
        },
    ));
    let create = || {
        let mut cache = MeshCache::new(".");
        assert!(cache.insert_prefetched("tube", tube(false)));
        let mut renderer = Renderer::new(cache);
        renderer.set_sample_count(1);
        renderer.set_taa(TaaSettings {
            enabled: false,
            ..Default::default()
        });
        renderer
    };
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "switch-shadow",
            "rgba8unorm",
            128,
            128,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let mut reused = create();
    let mut frames = std::collections::HashSet::new();
    for (shadow, weight) in [
        (true, 0.25),
        (true, 0.75),
        (false, 0.5),
        (false, 0.),
        (true, 1.),
        (false, 1.),
    ] {
        world.set_environment(SceneEnvironment {
            ambient: [0.25; 3],
            lights: vec![SceneLight {
                casts_shadow: shadow,
                shadow_resolution: 128,
                ..SceneLight::directional("sun", [0.32, -0.57, -1.], [1.; 3], 2.)
            }],
        });
        world.get_mut::<Morph>(id).unwrap().weights[0] = weight;
        let render = |r: &mut Renderer| {
            let stats = r
                .render(&gpu, target.as_texture().unwrap(), &world)
                .unwrap();
            assert_eq!(stats.directional_shadow_passes, if shadow { 4 } else { 0 });
            r.read_scene_hdr(&gpu).unwrap()
        };
        let image = render(&mut reused);
        assert!(
            image == render(&mut create()),
            "阴影 {shadow}，权重 {weight}"
        );
        frames.insert(image);
    }
    assert!(frames.len() >= 5);
}
