//! 一个形变网格的上下两段独立反向移动。用两个刚体表示完全相同的屏幕几何。
use crate::{
    orthographic_rh, GpuContext, Mesh, MeshCache, MorphTargets, Renderer, ResourceDesc,
    ResourceUsage, SceneView, TaaSettings,
};
use crate::{translation, SkinData};

mod load;
use xgc_world::{
    GlobalTransform, Material, MeshRenderer, Morph, SceneEnvironment, Skeleton, SkeletonPose, World,
};

#[derive(Copy, Clone, PartialEq)]
enum Drive {
    Morph,
    Skin,
    Combined,
    Switch,
}

fn paired_mesh() -> Mesh {
    let quad = Mesh::quad();
    let mut pos = Vec::new();
    let mut deltas = Vec::new();
    for sign in [1., -1.] {
        for [x, y, z] in &quad.positions {
            pos.push([x * 4. - 16. * sign, y * 36. + 26. * sign, *z]);
            deltas.push([sign * 32., 0., 0.]);
        }
    }
    let mut mesh = Mesh::new(pos, vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
    mesh.uvs = quad.uvs.repeat(2);
    mesh.morph = Some(MorphTargets {
        names: vec!["separate".into()],
        defaults: vec![0.],
        positions: vec![deltas],
        normals: Vec::new(),
    });
    mesh
}

#[test]
fn moving_morph_targets_track_previous_shape() {
    let capture = std::env::var_os("XGC_MORPH_MOTION").map(std::path::PathBuf::from);
    compare_motion(capture, false, Drive::Morph);
}

#[test]
fn independent_weights_and_transforms_share_one_model() {
    compare_motion(None, true, Drive::Morph);
}

#[test]
fn gpu_skin_tracks_independent_joints() {
    compare_motion(
        std::env::var_os("XGC_SKIN_MOTION").map(Into::into),
        false,
        Drive::Skin,
    );
}

#[test]
fn cpu_skin_tracks_morph_and_joints() {
    compare_motion(
        std::env::var_os("XGC_COMBINED_MOTION").map(Into::into),
        false,
        Drive::Combined,
    );
}

#[test]
fn skeleton_slots_survive_cpu_gpu_transitions() {
    compare_motion(None, true, Drive::Switch);
}

fn compare_motion(capture: Option<std::path::PathBuf>, independent: bool, drive: Drive) {
    let Ok(gpu) = GpuContext::headless() else {
        assert!(capture.is_none(), "采集需要显卡");
        return;
    };
    if matches!(drive, Drive::Skin | Drive::Switch) && !gpu.supports_full_skin_palette() {
        assert!(capture.is_none(), "采集需要完整骨骼矩阵绑定");
        return;
    }
    if let Some(dir) = &capture {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("device.txt"), format!("{:?}", gpu.adapter_info())).unwrap();
    }
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "morph-motion",
            "rgba8unorm",
            128,
            128,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let target = target.as_texture().unwrap();
    let mut worlds = [World::new(), World::new()];
    for world in &mut worlds {
        world.set_environment(SceneEnvironment {
            ambient: [1.; 3],
            lights: vec![],
        });
    }
    let mut bars = Vec::new();
    for i in 0..16 {
        let mut x = (i as f32 - 7.5) * 4. + 0.25;
        if independent {
            x += x.signum() * 14.;
        }
        let material = Material {
            base_color: if i % 2 == 0 {
                [0.95, 0.05, 0.02, 1.]
            } else {
                [0.02, 0.05, 0.95, 1.]
            },
            ..Default::default()
        };
        let pair = [26., -26.].map(|y| {
            worlds[0].spawn((
                GlobalTransform {
                    position: [x, y, -1024.],
                    scale: [4., 36., 1.],
                    ..Default::default()
                },
                MeshRenderer {
                    model: "builtin://quad".into(),
                },
                material.clone(),
            ))
        });
        let transform = GlobalTransform {
            position: [x, 0., -1024.],
            ..Default::default()
        };
        let renderer = MeshRenderer {
            model: "paired".into(),
        };
        let shape = Morph { weights: vec![0.] };
        let morph = worlds[1].spawn((transform, renderer, material, shape));
        bars.push((x, pair, morph));
    }
    if drive != Drive::Morph {
        let mut data = worlds[1].world_data();
        for entity in &mut data.entities {
            entity
                .components
                .push(xgc_world::ComponentData::from_component(&Skeleton {
                    joint_count: 2,
                }));
            entity
                .components
                .push(xgc_world::ComponentData::from_component(&SkeletonPose {
                    matrices: String::new(),
                }));
        }
        worlds[1].restore_world_data(&data).unwrap();
        for ((_, _, key), entry) in bars.iter_mut().zip(&data.entities) {
            *key = worlds[1].key(entry.id).unwrap();
        }
    }
    let mut renderers = std::array::from_fn::<_, 4, _>(|i| {
        let mut cache = MeshCache::new(".");
        let mut mesh = paired_mesh();
        if drive != Drive::Morph {
            mesh.skin = Some(SkinData {
                joints: vec![[0, 1, 0, 0]; 8],
                weights: (0..8)
                    .map(|i| {
                        if i < 4 {
                            [0.75, 0.25, 0., 0.]
                        } else {
                            [0.25, 0.75, 0., 0.]
                        }
                    })
                    .collect(),
                joint_nodes: vec![0, 1],
                inverse_bind: vec![translation(4., 0., 0.), translation(-4., 0., 0.)],
            });
        }
        if independent {
            mesh.morph.as_mut().unwrap().defaults[0] = 0.25;
        }
        assert!(cache.insert_prefetched("paired", mesh));
        let mut view = Renderer::new(cache);
        view.set_sample_count(1);
        view.set_taa(TaaSettings {
            enabled: true,
            history_weight: if i < 2 {
                0.
            } else {
                TaaSettings::default().history_weight
            },
        });
        view
    });
    let camera = orthographic_rh(-64., 64., -64., 64., 1., 2048.);
    let mut errors = Vec::new();
    for i in 0_i32..if capture.is_some() { 96 } else { 34 } {
        let dx = ((i % 32 - 16).abs() - 8) * 2;
        for &(x, ids, morph) in &bars {
            // 两组共用模型，一组周期性退回默认权重，另一组错相并暂停。
            let (shift, delta) = if independent {
                let phase = if x < 0. { i } else { i / 2 + 6 };
                ((i % 3 - 1) as f32, ((phase % 16 - 8).abs() - 4) * 2)
            } else {
                (0., dx)
            };
            for (id, sign) in ids.into_iter().zip([1., -1.]) {
                worlds[0].get_mut::<GlobalTransform>(id).unwrap().position[0] =
                    x + shift + delta as f32 * sign;
            }
            worlds[1]
                .get_mut::<GlobalTransform>(morph)
                .unwrap()
                .position[0] = x + shift;
            // 两段以 3:1 和 1:3 混合相同两根骨骼，反向移动量为单根位移的一半。
            let blend = match drive {
                Drive::Morph => (delta + 16) as f32 / 32.,
                Drive::Skin => 0.,
                Drive::Switch if (i + i32::from(x > 0.)) % 4 < 2 => 0.,
                Drive::Combined | Drive::Switch => {
                    if i % 2 == 0 {
                        0.25
                    } else {
                        0.5
                    }
                }
            };
            if drive != Drive::Morph {
                let t = 2. * (delta as f32 + 16. - blend * 32.) - 4.;
                worlds[1].get_mut::<SkeletonPose>(morph).unwrap().matrices =
                    ron::ser::to_string(&vec![translation(t, 0., 0.), translation(-t, 0., 0.)])
                        .unwrap();
            }
            let weights = &mut worlds[1].get_mut::<Morph>(morph).unwrap().weights;
            weights.clear();
            if drive != Drive::Morph || !independent || x > 0. || delta != -8 {
                weights.push(blend);
            }
        }
        let mut images = Vec::new();
        for (j, view) in renderers.iter_mut().enumerate() {
            let stats = view
                .render_view(
                    &gpu,
                    &worlds[j % 2],
                    SceneView::new(target, (camera, [0.; 3])),
                )
                .unwrap();
            assert_eq!(stats.draws, if j % 2 == 0 { 32 } else { 16 });
            if j % 2 == 1 && drive != Drive::Morph {
                assert_eq!(stats.draw_calls, 16);
                assert_eq!(
                    view.gpu_skin_mesh_count(),
                    usize::from(matches!(drive, Drive::Skin | Drive::Switch))
                );
            }
            let bytes = gpu.read_texture_rgba8(target, 128, 128).unwrap();
            if let Some(dir) = &capture {
                std::fs::write(dir.join(format!("{i}-{j}.rgba")), &bytes).unwrap();
            }
            images.push(bytes);
        }
        assert!(
            images[0] == images[1],
            "同帧形变与刚体的零历史对照不同，第 {i} 帧"
        );
        assert!(images[0].iter().step_by(4).any(|v| *v > 128));
        if i == 0 {
            assert!(images[0] == images[2] && images[0] == images[3]);
        }
        if independent {
            let mut mismatch = [0_u64; 4];
            for (pixel, (a, b)) in images[2]
                .chunks_exact(4)
                .zip(images[3].chunks_exact(4))
                .enumerate()
            {
                let section = usize::from(pixel % 128 >= 64) + 2 * usize::from(pixel / 128 >= 64);
                mismatch[section] += a
                    .iter()
                    .zip(b)
                    .map(|(&x, &y)| u64::from(x.abs_diff(y)))
                    .sum::<u64>();
            }
            if mismatch != [0; 4] {
                eprintln!("错相形变第 {i} 帧，左上、右上、左下、右下绝对差 {mismatch:?}");
            }
            errors.push(mismatch.iter().sum());
            continue;
        }
        let mut error = 0_u64;
        for (first, step) in [(24, dx), (76, -dx)] {
            for y in first..first + 28 {
                let start = ((y * 128 + 35 + step) * 4) as usize;
                let band = start..start + 58 * 4;
                for (&a, &b) in images[2][band.clone()].iter().zip(&images[3][band]) {
                    error += u64::from(a.abs_diff(b));
                }
            }
        }
        errors.push(error);
    }
    eprintln!("形变内部逐帧通道差 {errors:?}");
    assert_eq!(errors.iter().sum::<u64>(), 0, "形变历史未跟随顶点");
}
