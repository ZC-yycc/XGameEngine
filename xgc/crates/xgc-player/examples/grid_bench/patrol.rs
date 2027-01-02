//! 实窗双模型角色，固定相机、动作相位、形变和投射工作量。沿用 grid_bench 的设备与交换链。
use super::*;
use std::path::Path;
use xgc_render::TaaSettings;
use xgc_world::{Animator, Morph};

const WARM: usize = 24;
const MODELS: [&str; 2] = ["Scout.glb", "Ranger.glb"];

pub(super) fn run(
    gpu: &GpuContext,
    surface: &wgpu::Surface<'_>,
    events: &mut EventLoop<()>,
    screen: &mut Screen,
    root: &Path,
    threads: usize,
) {
    let plan = fs::read_to_string(root.join("plan.txt")).unwrap();
    let mut args = plan.split_whitespace();
    let kind = args.next().unwrap();
    let frames: usize = args.next().unwrap().parse().unwrap();
    let count: usize = args.next().unwrap().parse().unwrap();
    assert!(args.next().is_none() && frames >= 100 && [16, 64].contains(&count));
    let width = if count == 16 { 4 } else { 8 };
    let mut cache = MeshCache::new(root);
    let work = MODELS.map(|name| {
        let mesh = cache.get(name).unwrap().expect("角色资产");
        assert!(mesh.animations.is_some() && mesh.texture.is_some());
        assert_eq!(mesh.normals.len(), mesh.positions.len());
        assert_eq!(mesh.morph.as_ref().unwrap().positions.len(), 1);
        let skin = mesh.skin.as_ref().unwrap();
        assert_eq!(skin.joints.len(), mesh.positions.len());
        [
            mesh.positions.len(),
            mesh.indices.len() / 3,
            skin.inverse_bind.len(),
        ]
    });
    let mut renderer = Renderer::new(cache);
    renderer.set_parallel_threads(threads).unwrap();
    renderer.set_sample_count(1);
    renderer.set_taa(TaaSettings {
        enabled: true,
        ..Default::default()
    });
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        ambient: [0.24, 0.27, 0.33],
        lights: vec![SceneLight {
            casts_shadow: true,
            shadow_resolution: 1024,
            ..SceneLight::directional("sun", [0.42, -0.77, -0.48], [1., 0.93, 0.81], 3.6)
        }],
    });
    let (pitch, eye) = if count == 16 {
        (-0.298_f32, 2.65)
    } else {
        (-0.422_f32, 4.25)
    };
    let (s, c) = (pitch * 0.5).sin_cos();
    world.spawn((
        GlobalTransform {
            position: [0., eye, 0.],
            rotation: [s, 0., 0., c],
            ..Default::default()
        },
        Camera {
            fov_y_deg: 49.,
            near: 0.18,
            far: 50.,
            active: true,
        },
    ));
    world.spawn((
        GlobalTransform {
            position: [0., -0.082, -9.],
            scale: [30., 0.16, 29.],
            ..Default::default()
        },
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Material {
            base_color: [0.16, 0.197, 0.233, 1.],
            ..Default::default()
        },
    ));
    let mut actors = Vec::new();
    for i in 0..count {
        let row = i / width;
        let col = i % width;
        let spacing = if count == 16 { 1.36 } else { 1.21 };
        let x = (col as f32 - (width - 1) as f32 / 2.) * spacing
            + if row % 2 == 1 { 0.23 } else { -0.23 };
        let z = if count == 16 { -3.5 } else { -5.1 } - row as f32 * 1.91;
        let (s, c) = (-x * 0.048).sin_cos();
        let moving = match kind {
            "skin" => false,
            "mix" => (row + col / 2) % 4 == 0,
            "combined" => true,
            _ => panic!("未知测试组"),
        };
        let actor = world.spawn((
            GlobalTransform {
                position: [x, 0., z],
                rotation: [0., s, 0., c],
                ..Default::default()
            },
            MeshRenderer {
                model: MODELS[(col + row) % 2].into(),
            },
            Animator {
                clip: if (col / 2 + row) % 2 == 0 {
                    "Watch"
                } else {
                    "Signal"
                }
                .into(),
                duration: 2.,
                ..Default::default()
            },
            Morph { weights: vec![0.] },
        ));
        actors.push((actor, moving));
    }
    let text = GameText::default();
    let window = screen.window.as_ref().unwrap().clone();
    let mut samples = Vec::with_capacity(frames);
    let mut captures = Vec::new();
    let end = frames + WARM;
    for f in 0..end + 4 {
        let now = Instant::now();
        for (i, &(key, cloth)) in actors.iter().enumerate() {
            let t = f as f32 / 60. * (0.83 + (i % 11) as f32 * 0.034) + (i * 37 % 127) as f32 / 64.;
            world.get_mut::<Animator>(key).unwrap().time = t % 2.;
            if cloth {
                world.get_mut::<Morph>(key).unwrap().weights[0] = 0.5 + 0.47 * (t * 3.7).sin();
            }
        }
        let update = now.elapsed().as_nanos();
        let target = surface.get_current_texture().unwrap();
        let acquire = now.elapsed().as_nanos();
        let stats = renderer
            .render_game(gpu, &target.texture, &world, &text)
            .unwrap();
        let rendered = now.elapsed().as_nanos();
        assert_eq!(stats.draws, count + 1);
        assert_eq!(stats.draw_calls, count + 1);
        assert_eq!(stats.directional_shadow_passes, 4);
        assert_eq!(stats.directional_shadow_draw_calls, 4 * (count + 1));
        assert_eq!(
            renderer.gpu_skin_mesh_count(),
            if kind == "combined" { 0 } else { 2 }
        );
        if f >= end {
            assert_eq!(window.inner_size(), screen.extent);
            let pixels = gpu
                .read_texture_rgba8(&target.texture, screen.extent.width, screen.extent.height)
                .unwrap();
            let hdr = renderer.read_scene_hdr(gpu).unwrap();
            let j = f - end;
            fs::write(root.join(format!("frame-{j}.rgba")), pixels).unwrap();
            fs::write(root.join(format!("frame-{j}.hdr")), hdr).unwrap();
            captures.push(f);
        }
        window.pre_present_notify();
        target.present();
        let present = now.elapsed().as_nanos();
        events.pump_app_events(Some(Duration::ZERO), screen);
        if (WARM..end).contains(&f) {
            samples.push([update, acquire, rendered, present, now.elapsed().as_nanos()]);
        }
    }
    let record = serde_json::json!({
        "work":work,"kind":kind,"actors":count,"captures":captures,
        "garments":actors.iter().filter(|(_,cloth)|*cloth).count(),
        "meshes":renderer.gpu_skin_mesh_count(),"casters":(count+1)*4,
        "device":format!("{:?}",gpu.adapter_info()),"samples":samples,
    });
    fs::write(
        root.join("patrol.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
}
