//! 用独立的完整绘制对照分组后的游戏帧，包括时域历史、画外阴影与跨块移动。
use std::{fs, path::PathBuf};
use xgc_render::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage, TaaSettings};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, SceneLight, Velocity, World,
};

const N: usize = 8_221;
const SIZE: (u32, u32) = (192, 108);

#[test]
fn moving_blocks_match_full_frames_and_keep_history() {
    let out = std::env::var_os("XGC_CLUSTER_OUT").map(PathBuf::from);
    let Ok(gpu) = GpuContext::headless() else {
        assert!(out.is_none(), "采集需要 GPU");
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    if let Some(dir) = &out {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("device.txt"), format!("{:?}", gpu.adapter_info())).unwrap();
    }
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "moving-blocks",
            "rgba8unorm",
            SIZE.0,
            SIZE.1,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let target = target.as_texture().unwrap();
    let mut runs = [0, 1, 8].map(|threads| {
        let mut world = World::new();
        world.set_environment(SceneEnvironment {
            ambient: [0.17; 3],
            lights: vec![SceneLight {
                casts_shadow: true,
                shadow_resolution: 512,
                ..SceneLight::directional("sun", [0.4, -0.6, -1.], [1.; 3], 1.0)
            }],
        });
        let eye = world.spawn((
            GlobalTransform::default(),
            Camera {
                active: true,
                fov_y_deg: 60.,
                near: 0.25,
                far: 110.,
            },
        ));
        let keys = (0..N)
            .map(|i| {
                world.spawn((
                    GlobalTransform::default(),
                    MeshRenderer {
                        model: "builtin://cube".into(),
                    },
                    Material {
                        base_color: [0.1 + (i % 7) as f32 * 0.14, 0.4, 0.8, 1.],
                        ..Default::default()
                    },
                ))
            })
            .collect::<Vec<_>>();
        if threads == 0 {
            // 额外空实体禁止复用绘制列表，不改变任何可见实体及其持久 ID。
            world.spawn((Velocity::default(),));
        }
        let mut renderer = Renderer::new(MeshCache::new("."));
        renderer.set_sample_count(1);
        renderer.set_taa(TaaSettings {
            enabled: true,
            ..Default::default()
        });
        if threads == 8 {
            renderer.set_parallel_threads(threads).unwrap();
        }
        (threads, renderer, world, eye, keys)
    });
    let mut previous = Vec::new();
    let mut report = String::new();
    let mut busy = 0;
    for step in 0..if out.is_some() { 320 } else { 12 } {
        let mut reference = None;
        let mut serial = None;
        let mut record = vec![step];
        for (threads, renderer, world, eye, keys) in &mut runs {
            let time = step as f32 * 0.045;
            let camera = world.get_mut::<GlobalTransform>(*eye).unwrap();
            camera.position = [time.sin() * 12., 0., 0.];
            let (s, c) = (0.23 * (time * 1.4).sin()).sin_cos();
            camera.rotation = [0., s, 0., c];
            for (i, &key) in keys.iter().enumerate() {
                let tr = world.get_mut::<GlobalTransform>(key).unwrap();
                // 非整块行宽，间隙跟随时间移动。每八帧改变切点附近与尾行的基向量，其他帧只平移。
                let phase = time + (i % 31) as f32 * 0.2;
                let lane = (i + step % 23) % 131;
                tr.position = [
                    lane as f32 - 65.,
                    (i / 131) as f32 - 31. + phase.sin() * 0.3,
                    -21. + phase.cos() * 2.,
                ];
                let special = (i % 1024 < 3 || i == N - 1) && step % 8 == 4;
                tr.scale = if special {
                    [1.4, 0.35, 0.85]
                } else {
                    [0.72; 3]
                };
                tr.rotation = if special {
                    [0., 0., 0.6, 0.8]
                } else {
                    [0., 0., 0., 1.]
                };
            }
            renderer.begin_visibility_capture();
            let stats = renderer
                .render_game(&gpu, target, world, &Default::default())
                .unwrap();
            let sample = renderer.end_visibility_capture().unwrap().game.unwrap();
            let upload = renderer.last_instance_upload_bytes();
            let workers = renderer.last_view_workers();
            assert_eq!(renderer.taa_history_size(), Some(SIZE));
            assert_eq!(
                (
                    stats.draws,
                    stats.draw_calls,
                    stats.directional_shadow_passes
                ),
                (N, 1, 4)
            );
            assert_eq!(sample.instances.len(), N);
            if *threads == 0 {
                assert_eq!((sample.groups, sample.culled), (0, 0));
            } else {
                assert!(sample.groups > 0 && sample.culled > 0 && sample.culled < N);
                assert_eq!(
                    upload,
                    N * if step < 2 || matches!(step % 8, 4 | 5) {
                        96
                    } else {
                        16
                    }
                );
                let order = sample
                    .instances
                    .iter()
                    .map(|x| (x.entity, x.group, x.culled, x.shadow_culled, x.position))
                    .collect::<Vec<_>>();
                if *threads == 1 {
                    assert_eq!(workers, 0);
                    serial = Some((stats, order));
                } else {
                    busy = busy.max(workers);
                    assert!(
                        serial.as_ref() == Some(&(stats, order)),
                        "第 {step} 帧实例、分组或阴影计数改变"
                    );
                }
            }
            record.extend([
                workers as usize,
                upload,
                sample.groups,
                sample.culled,
                sample.shadow_culled,
                stats.directional_shadow_draw_calls,
            ]);
            let pixels = gpu.read_texture_rgba8(target, SIZE.0, SIZE.1).unwrap();
            if let Some(dir) = &out {
                fs::write(dir.join(format!("{step}-{threads}.rgba")), &pixels).unwrap();
            }
            if let Some(want) = &reference {
                assert!(*want == pixels, "第 {step} 帧 {threads} 线程与完整绘制不同");
            } else {
                assert!(previous != pixels);
                reference = Some(pixels);
            }
        }
        previous = reference.unwrap();
        if out.is_some() {
            report.push_str(&serde_json::to_string(&record).unwrap());
            report.push('\n');
        }
    }
    if let Some(dir) = &out {
        assert!(busy > 1);
        fs::write(dir.join("work.jsonl"), report).unwrap();
    }
}
