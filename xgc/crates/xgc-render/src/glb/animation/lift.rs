//! 同一台升降平台在同一时刻由两种姿态来源驱动。只比较姿态来源对阴影的影响。
use super::*;
use crate::{
    identity, translation, GpuContext, Mesh, MeshCache, Renderer, ResourceDesc, ResourceUsage,
    SkinData,
};
use xgc_world::{
    Animator, Camera, GlobalTransform, MeshRenderer, SceneEnvironment, SceneLight, Skeleton,
    SkeletonPose, World,
};

const W: u32 = 320;
const H: u32 = 180;

fn platform() -> Mesh {
    platform_with_travel(8.)
}

fn platform_with_travel(distance: f32) -> Mesh {
    let mut mesh = Mesh::cube();
    for p in &mut mesh.positions {
        *p = [p[0] * 18., p[1] * 0.2, p[2] * 12.];
    }
    mesh.skin = Some(SkinData {
        joints: vec![[0; 4]; mesh.positions.len()],
        weights: vec![[1., 0., 0., 0.]; mesh.positions.len()],
        joint_nodes: vec![0],
        inverse_bind: vec![identity()],
    });
    let channels = vec![AnimationChannel {
        node: 0,
        path: AnimationPath::Translation,
        interpolation: Interpolation::Linear,
        times: vec![0., 1.],
        values: vec![0., 0., 0., 0., -distance, 0.],
    }];
    mesh.animations = Some(AnimationSet {
        nodes: vec![AnimationNode {
            name: "deck".into(),
            parent: None,
            translation: [0.; 3],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        }],
        clips: vec![AnimationClip {
            name: "lower".into(),
            duration: 1.,
            layout: ChannelLayout::new(&channels),
            channels,
            weights: vec![],
        }],
    });
    mesh
}

fn scene(t: f32, clip: bool, shadows: bool) -> World {
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        lights: vec![SceneLight {
            casts_shadow: shadows,
            shadow_resolution: 512,
            ..SceneLight::directional("sun", [0.62, -1., 0.], [1.; 3], 3.)
        }],
        ambient: [0.05; 3],
    });
    let half = std::f32::consts::FRAC_1_SQRT_2;
    world.spawn((
        GlobalTransform {
            position: [0., 7., 0.],
            rotation: [-half, 0., 0., half],
            ..Default::default()
        },
        Camera {
            active: true,
            near: 0.1,
            far: 40.,
            fov_y_deg: 48.,
        },
    ));
    world.spawn((
        GlobalTransform {
            position: [-1., 1., 0.],
            ..Default::default()
        },
        MeshRenderer {
            model: "builtin://cube".into(),
        },
    ));
    let deck = MeshRenderer {
        model: "deck".into(),
    };
    if clip {
        world.spawn((
            GlobalTransform::default(),
            deck,
            Animator {
                clip: "lower".into(),
                time: t,
                duration: 1.,
                ..Default::default()
            },
        ));
    } else {
        world.spawn((
            GlobalTransform::default(),
            deck,
            Skeleton { joint_count: 1 },
            SkeletonPose {
                matrices: ron::to_string(&[translation(0., -8. * t, 0.)].as_slice()).unwrap(),
            },
        ));
    }
    world
}

#[test]
fn animation_pose_matches_framing_and_cascade_bounds() {
    let mut meshes = MeshCache::new(".");
    assert!(meshes.insert_prefetched("deck", platform()));
    let mut poses = crate::animated_pose::PoseCache::default();
    let mut misses = [0; 2];
    for frame in 1..=24 {
        let t = frame as f32 / 32.;
        let world = scene(t, true, true);
        let reference = crate::scene_bounds(&scene(t, false, true), &mut meshes)
            .unwrap()
            .unwrap();
        assert!(
            (reference.min[1] + 8. * t + 0.1).abs() < 1e-5,
            "场景姿态必须驱动平台"
        );
        let mut list = crate::build_draw_list(&world);
        poses.resolve(&mut meshes, &mut list).unwrap();
        let deck = list
            .items
            .iter()
            .find(|item| item.model.as_ref() == "deck")
            .unwrap();
        assert_eq!(
            deck.pose.as_deref(),
            Some([translation(0., -8. * t, 0.)].as_slice())
        );
        let framing = crate::scene_bounds(&world, &mut meshes).unwrap().unwrap();
        let shadow = crate::shot::model_bounds(&world, &mut meshes, Some(&list))
            .unwrap()
            .unwrap();
        misses[0] += usize::from(framing != reference);
        misses[1] += usize::from(shadow != reference);
        if frame == 24 {
            eprintln!(
                "lift Y minimum: scene {} clip {} shadow {}",
                reference.min[1], framing.min[1], shadow.min[1]
            );
        }
    }
    assert_eq!(misses, [0, 0], "模型动画没有进入取景或阴影包围");
}

#[test]
fn shadow_bounds_sample_the_primary_clip_after_switching_lod() {
    use xgc_world::{LodGroup, LodLevel};
    let mut meshes = MeshCache::new(".");
    assert!(meshes.insert_prefetched("near", platform()));
    assert!(meshes.insert_prefetched("far", platform_with_travel(1.)));
    let mut world = World::new();
    world.spawn((
        GlobalTransform::default(),
        LodGroup {
            levels: vec![
                LodLevel {
                    model: "near".into(),
                    max_distance: 2.,
                },
                LodLevel {
                    model: "far".into(),
                    max_distance: 10.,
                },
            ],
        },
        Animator {
            clip: "lower".into(),
            time: 0.75,
            duration: 1.,
            ..Default::default()
        },
    ));
    let mut list =
        crate::draw::build_draw_list_for_camera(&world, [0., 5., 0.], 1., &Default::default());
    crate::animated_pose::PoseCache::default()
        .resolve(&mut meshes, &mut list)
        .unwrap();
    assert_eq!(list.items[0].model.as_ref(), "far");
    assert_eq!(
        list.items[0].pose.as_deref(),
        Some([translation(0., -0.75, 0.)].as_slice())
    );
    let bounds = crate::shot::model_bounds(&world, &mut meshes, Some(&list))
        .unwrap()
        .unwrap();
    assert!((bounds.min[1] + 6.1).abs() < 1e-5);
}

#[test]
fn inactive_animator_keeps_unposed_bounds() {
    let mut mesh = platform();
    mesh.animations.as_mut().unwrap().nodes[0].translation[1] = -2.;
    let mut meshes = MeshCache::new(".");
    assert!(meshes.insert_prefetched("deck", mesh));
    let mut world = World::new();
    world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "deck".into(),
        },
        Animator::default(),
    ));
    let mut list = crate::build_draw_list(&world);
    crate::animated_pose::PoseCache::default()
        .resolve(&mut meshes, &mut list)
        .unwrap();
    assert!(list.items[0].pose.is_none());
    let bounds = crate::scene_bounds(&world, &mut meshes).unwrap().unwrap();
    assert!(
        (bounds.min[1] + 0.1).abs() < 1e-5,
        "空动画不应应用模型中未播放的骨骼 {:?}",
        bounds.min
    );
}

#[test]
fn animated_platform_receives_the_same_shadow_as_explicit_pose() {
    let out = std::env::var_os("XGC_LIFT_FRAMES").map(std::path::PathBuf::from);
    let Ok(gpu) = GpuContext::headless() else {
        assert!(out.is_none(), "采集需要显卡");
        return;
    };
    if let Some(dir) = &out {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("device.txt"), format!("{:?}", gpu.adapter_info())).unwrap();
    }
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "animated-platform",
            "rgba8unorm",
            W,
            H,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut cache = MeshCache::new(".");
    assert!(cache.insert_prefetched("deck", platform()));
    let mut renderer = Renderer::new(cache);
    renderer.set_sample_count(1);
    let mut different = 0;
    let mut visible = 0;
    for frame in 0..24 {
        let t = frame as f32 / 32.;
        let mut render = |clip, shadows, name| {
            let stats = renderer
                .render(&gpu, texture, &scene(t, clip, shadows))
                .unwrap();
            assert_eq!(stats.draws, 2);
            assert_eq!(
                stats.directional_shadow_draw_calls,
                if shadows { 8 } else { 0 }
            );
            let pixels = gpu.read_texture_rgba8(texture, W, H).unwrap();
            if let Some(dir) = &out {
                std::fs::write(dir.join(format!("{name}-{frame}.rgba")), &pixels).unwrap();
            }
            pixels
        };
        let off = render(false, false, "off");
        let reference = render(false, true, "reference");
        let animated = render(true, true, "clip");
        let unlit = render(true, false, "clipoff");
        assert_eq!(off.len(), unlit.len());
        assert!(off == unlit, "关闭阴影后两种输入几何必须相同");
        let count = |a: &[u8], b: &[u8]| {
            a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(p, q)| p[..3] != q[..3])
                .count()
        };
        let changed = count(&reference, &animated);
        let pixels = count(&off, &reference);
        if out.is_some() {
            eprintln!("lift {frame} reference {pixels} mismatch {changed}");
        }
        visible += usize::from(pixels > 40);
        different += usize::from(changed > 0);
    }
    assert!(visible >= 20, "接影画面不充分 {visible}");
    assert_eq!(different, 0, "模型剪辑的接影与显式姿态不同");
}
