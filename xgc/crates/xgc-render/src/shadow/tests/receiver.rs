//! 镜头只看湿墙。把球体放在上边界以外，用投影观察四级切换和轻微几何差异。
use super::far::proxy;
use crate::{GpuContext, Mesh, MeshCache, Renderer, ResourceDesc, ResourceUsage, ShadowSettings};
use serde_json::json;
use std::{
    fs::File,
    io::{BufWriter, Write},
};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, SceneLight, World,
};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const FRAMES: usize = 320;
const SIZES: [f32; 4] = [0.55, 0.95, 1.45, 2.2];
const RAIN: &str = include_str!("../../../examples/rain.wgsl");

// 相同顶点地址和局部盒。最后一项只交退化三角形，用来量实际落在墙上的阴影。
fn models() -> [(&'static str, Mesh); 5] {
    let mut empty = Mesh::sphere();
    empty.indices = vec![0, 0, 0];
    [
        ("full", proxy("full", 1, 1)),
        ("north", Mesh::sphere()),
        ("poles", proxy("poles", 1, 1)),
        ("r24s16", proxy("r24s16", 1, 2)),
        ("empty", empty),
    ]
}

fn pose(step: usize, oblique: bool) -> (f32, [f32; 3], [GlobalTransform; 4]) {
    let t = std::f32::consts::TAU * step as f32 / FRAMES as f32;
    let distance = 50. - 44. * t.cos();
    let light = if oblique {
        [
            -1.6 + 0.04 * (t * 3.).sin(),
            -1.,
            -0.88 + 0.025 * (t * 2.).cos(),
        ]
    } else {
        [0.095 * (t * 3.).sin(), -1., -0.60 + 0.065 * (t * 2.).cos()]
    };
    let bodies = std::array::from_fn(|i| {
        let angle = t * 2. + i as f32;
        let (s, c) = (angle * 0.5).sin_cos();
        let x = if oblique {
            0.06 + 0.28 * i as f32
        } else {
            0.32 * (i as f32 - 1.5)
        };
        GlobalTransform {
            position: [
                distance * (x + 0.035 * angle.sin()),
                0.59 * distance,
                0.35 * distance,
            ],
            rotation: [s, 0., 0., c],
            scale: [SIZES[i]; 3],
        }
    });
    (distance, light, bodies)
}

#[test]
fn moving_casters_stay_out_of_view_and_project_inside_the_wall() {
    let slope = (22.5_f32.to_radians()).tan();
    for (step, oblique) in (0..FRAMES).flat_map(|i| [(i, true), (i, false)]) {
        let (d, sun, bodies) = pose(step, oblique);
        for body in bodies {
            let [x, y, z] = body.position;
            let radius = body.scale[0] * 0.5;
            // 解析球体包住所有三角形。最近下缘仍高于最远可能深度对应的上边界。
            assert!(y - radius > slope * (d - z + radius));
            assert!((y - z * sun[1] / sun[2]).abs() < slope * d);
            assert!((x - z * sun[0] / sun[2]).abs() < slope * d * WIDTH as f32 / HEIGHT as f32);
        }
    }
}

#[test]
fn offscreen_spheres_have_valid_depth_across_splits() {
    use crate::camera::{invert, perspective_rh_zo, transform_point};
    use crate::shot::Bounds;
    let inverse = invert(perspective_rh_zo(
        45_f32.to_radians(),
        WIDTH as f32 / HEIGHT as f32,
        0.25,
        240.,
    ))
    .unwrap();
    let mut clipped = [0; 4];
    for step in 0..FRAMES {
        let (d, sun, bodies) = pose(step, false);
        let mut scene = Bounds {
            min: [-78., -46., -128.5 - d],
            max: [78., 46., -d],
        };
        for body in bodies {
            let radius = 0.5 * body.scale[0];
            scene.max[1] = scene.max[1].max(body.position[1] + radius);
            scene.max[2] = scene.max[2].max(body.position[2] + radius - d);
        }
        let fit = crate::shadow::cascade_shadow_matrices(
            [0., 0., f64::from(d)],
            inverse,
            [0.; 3],
            sun,
            &scene,
            512,
            4,
            0.1,
        )
        .unwrap();
        let level = fit.splits.iter().position(|&s| d <= s).unwrap();
        let end = level + usize::from(level < 3 && d > fit.splits[level] * 0.9);
        for (i, matrix) in fit.view_proj.iter().enumerate().take(end + 1).skip(level) {
            let dz = (matrix[2].powi(2) + matrix[6].powi(2) + matrix[10].powi(2)).sqrt();
            for body in bodies {
                let [x, y, z] = body.position;
                let p = transform_point(*matrix, [x, y, z - d, 1.]);
                assert!(p[0].abs() <= 1. && p[1].abs() <= 1.);
                let radius = dz * 0.5 * body.scale[0];
                if p[2] < radius || p[2] + radius > 1. {
                    clipped[i] += 1;
                }
            }
        }
    }
    assert_eq!(clipped, [0; 4], "各级近面或远面裁掉的球体次数");
}

#[test]
fn upstream_depth_preserves_xy_and_bias_and_caps_distant_outliers() {
    use crate::camera::{invert, perspective_rh_zo, transform_point};
    use crate::shot::Bounds;
    let inverse = invert(perspective_rh_zo(
        45_f32.to_radians(),
        WIDTH as f32 / HEIGHT as f32,
        0.25,
        240.,
    ))
    .unwrap();
    let fit = |height| {
        let bounds = Bounds {
            min: [-1., -1., -180.],
            max: [1., height, 0.],
        };
        crate::shadow::cascade_shadow_matrices(
            [0.; 3],
            inverse,
            [0.; 3],
            [0., -1., 0.],
            &bounds,
            1024,
            4,
            0.1,
        )
        .unwrap()
    };
    let floor = fit(0.);
    let tower = fit(100.);
    let distant = fit(2000.);
    assert_eq!(distant, fit(200000.));
    assert_eq!(floor.depth_scale, [1.; 4]);
    for fit in [tower, distant] {
        assert_eq!(floor.splits, fit.splits);
        for i in 0..4 {
            let a = floor.view_proj[i];
            let b = fit.view_proj[i];
            for j in 0..16 {
                if j % 4 != 2 {
                    assert_eq!(a[j], b[j]);
                }
            }
            let z = |m| transform_point(m, [0., 100., -fit.splits[i], 1.])[2];
            assert!(z(a) < 0. && (0.0..1.0).contains(&z(b)));
            let scale = fit.depth_scale[i];
            assert!(scale > 0. && scale < 1.);
            // 竖直光下，投影矩阵的 Y→Z 系数就是每米深度变化量。
            assert!((b[6] - a[6] * scale).abs() < 1e-6);
            let growth = b[6].abs().recip() - a[6].abs().recip();
            if fit == distant {
                assert!((growth - 120.).abs() < 0.001);
            } else {
                assert!(growth > 0. && growth < 100.);
            }
        }
    }
}

fn count_changes(a: &[u8], b: &[u8], stride: usize) -> usize {
    assert_eq!(a.len(), b.len());
    if a == b {
        return 0;
    }
    a.chunks_exact(stride)
        .zip(b.chunks_exact(stride))
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
#[ignore = "需要独占 Window、Release 和空的 XGC_RECEIVER_OUT 目录"]
fn measure_cascade_receivers() {
    measure(false, false);
}

#[test]
#[ignore = "需要独占 Window、Release 和空的 XGC_RECEIVER_OUT 目录"]
fn measure_oblique_receivers() {
    measure(true, false);
}

#[test]
#[ignore = "需要独占 Window、Release 和空的 XGC_RECEIVER_OUT 目录"]
fn measure_cascade_reference() {
    measure(false, true);
}

#[test]
#[ignore = "需要独占 Window、Release 和空的 XGC_RECEIVER_OUT 目录"]
fn measure_oblique_reference() {
    measure(true, true);
}

// 从实际上传的四张正交光矩阵，求包围四个球的裁剪深度区间。上界小于零说明全部在近面以外。
fn depth_ranges(frame: &[u8], bodies: &[GlobalTransform; 4]) -> [[f32; 2]; 4] {
    std::array::from_fn(|layer| {
        let z: [f32; 4] = std::array::from_fn(|col| {
            let at = 256 + layer * 64 + col * 16 + 8;
            f32::from_le_bytes(frame[at..at + 4].try_into().unwrap())
        });
        let rate = (z[0] * z[0] + z[1] * z[1] + z[2] * z[2]).sqrt();
        let mut range = [f32::INFINITY, f32::NEG_INFINITY];
        for body in bodies {
            let [x, y, depth] = body.position;
            let center = x * z[0] + y * z[1] + depth * z[2] + z[3];
            let radius = body.scale[0] * 0.5 * rate;
            range = [range[0].min(center - radius), range[1].max(center + radius)];
        }
        range
    })
}

fn measure(oblique: bool, reference_depth: bool) {
    if cfg!(debug_assertions) {
        panic!("请使用 Release");
    }
    let out = std::path::PathBuf::from(std::env::var_os("XGC_RECEIVER_OUT").unwrap());
    std::fs::create_dir(&out).unwrap();
    let mut report = BufWriter::new(File::create_new(out.join("receiver.jsonl")).unwrap());
    let mut images = BufWriter::new(File::create_new(out.join("receiver.rgba")).unwrap());
    let gpu = GpuContext::headless().unwrap();
    let info = gpu.adapter_info();
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "receiver",
            "rgba8unorm-srgb",
            WIDTH,
            HEIGHT,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap()
        .into_texture()
        .unwrap();
    let mut world = World::new();
    let eye = world.spawn((
        GlobalTransform::default(),
        Camera {
            fov_y_deg: 45.,
            near: 0.25,
            far: 240.,
            active: true,
        },
    ));
    // 墙面正好在 z=0。墙后的箱子使场景远端始终越过方向光的 120 米上限。
    // 把墙后箱子升到所有阴影图外，让场景包围盒触发上游距离上限，得到宽深度参考。
    let height = if reference_depth { 1500. } else { 0. };
    for (y, z, scale) in [(0., -0.25, [156., 92., 0.5]), (height, -128., [1.; 3])] {
        world.spawn((
            GlobalTransform {
                position: [0., y, z],
                scale,
                ..Default::default()
            },
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            Material {
                base_color: [0.63, 0.45, 0.28, 1.],
                ..Default::default()
            },
        ));
    }
    let keys = SIZES.map(|_| {
        world.spawn((
            GlobalTransform::default(),
            MeshRenderer {
                model: "caster".into(),
            },
            Material::default(),
        ))
    });
    let text = xgc_asset::localization::GameText::default();
    let variants = models();
    let geometry: Vec<_> = variants
        .iter()
        .map(|(tag, m)| (*tag, m.indices.len() / 3))
        .collect();
    writeln!(
        report,
        "{}",
        json!({"device":format!("{info:?}"), "extent":[WIDTH,HEIGHT],
        "oblique":oblique, "wide":reference_depth, "frames":FRAMES, "diameters":SIZES,"geometry":geometry,"shadow":512,"blend":0.1})
    )
    .unwrap();
    let mut renderers = variants.map(|(_, mesh)| {
        let mut cache = MeshCache::new(".");
        assert!(cache.insert_prefetched("caster", mesh));
        let mut r = Renderer::new(cache);
        r.set_sample_count(1);
        r.set_shadow_settings(ShadowSettings {
            softness: 0.,
            cascade_blend: 0.1,
        });
        assert!(r.set_surface_shader(&gpu, "rain.wgsl", RAIN).unwrap());
        r
    });
    for step in 0..FRAMES {
        let (d, sun, bodies) = pose(step, oblique);
        world.get_mut::<GlobalTransform>(eye).unwrap().position[2] = d;
        for (&key, tr) in keys.iter().zip(bodies) {
            *world.get_mut::<GlobalTransform>(key).unwrap() = tr;
        }
        world.set_environment(SceneEnvironment {
            ambient: [0.08; 3],
            lights: vec![SceneLight {
                casts_shadow: true,
                shadow_resolution: 512,
                ..SceneLight::directional("sun", sun, [1.; 3], 3.)
            }],
        });
        let mut reference: Option<crate::RigidFrameProbe> = None;
        let mut errors = Vec::new();
        for r in &mut renderers {
            let (stats, probe) = r.probe_rigid_game(&gpu, &target, &world, &text).unwrap();
            assert_eq!(
                (
                    stats.draws,
                    stats.draw_calls,
                    stats.directional_shadow_draw_calls
                ),
                (6, 2, 8)
            );
            assert_eq!(
                (probe.shadow_size, probe.depth.len()),
                (512, 4 * 512 * 512 * 4)
            );
            assert_eq!(probe.hdr.len(), WIDTH as usize * HEIGHT as usize * 8);
            let rgba = gpu.read_texture_rgba8(&target, WIDTH, HEIGHT).unwrap();
            images.write_all(&rgba).unwrap();
            if let Some(prev) = &reference {
                assert_eq!(probe.frame, prev.frame);
                assert_eq!(probe.casters, prev.casters);
                assert_eq!(probe.instances, prev.instances);
                let mut changes = [0; 5];
                for (i, (x, y)) in probe
                    .depth
                    .chunks_exact(512 * 512 * 4)
                    .zip(prev.depth.chunks_exact(512 * 512 * 4))
                    .enumerate()
                {
                    changes[i] = count_changes(x, y, 4);
                }
                changes[4] = count_changes(&probe.hdr, &prev.hdr, 8);
                errors.push(changes);
            } else {
                reference = Some(probe);
            }
        }
        let frame = reference.unwrap().frame;
        let splits: [f32; 4] = std::array::from_fn(|i| {
            f32::from_le_bytes(frame[512 + 4 * i..516 + 4 * i].try_into().unwrap())
        });
        let layer = splits.iter().position(|&s| d <= s).unwrap();
        let blend = layer < 3 && d > splits[layer] * 0.9;
        let scalar = |at: usize| f32::from_le_bytes(frame[at..at + 4].try_into().unwrap());
        assert_eq!(scalar(540), 4.);
        assert_eq!(scalar(572), crate::SHADOW_DEPTH_BIAS);
        let scale: [f32; 4] = std::array::from_fn(|i| scalar(544 + i * 4));
        let spans: [f32; 4] = std::array::from_fn(|i| {
            let base = 256 + 64 * i + 8;
            1. / (scalar(base).powi(2) + scalar(base + 16).powi(2) + scalar(base + 32).powi(2))
                .sqrt()
        });
        let row = json!({"step":step,"distance":d,"sun":sun,"splits":splits,
            "depth_scale":scale, "spans":spans,
            "layer":layer,"blend":blend,"caster_z":depth_ranges(&frame, &bodies),"changes":errors});
        writeln!(report, "{row}").unwrap();
    }
    images.flush().unwrap();
    report.flush().unwrap();
}
