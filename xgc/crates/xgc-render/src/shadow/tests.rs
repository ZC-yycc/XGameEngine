mod far;
mod receiver;
mod rigid_load;

use super::fit_directional_shadow;
use crate::shot::Bounds;
use crate::transform_point;

fn project(matrix: crate::Mat4, point: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = transform_point(matrix, [point[0], point[1], point[2], 1.0]);
    [x / w, y / w, z / w]
}

#[test]
fn empty_bounds_have_no_shadow_fit() {
    assert!(fit_directional_shadow([0.0, -1.0, 0.0], &Bounds::EMPTY).is_none());
}

#[test]
fn fit_covers_the_whole_scene() {
    let bounds = Bounds {
        min: [-12.0, -1.0, -12.0],
        max: [12.0, 9.0, 12.0],
    };
    let matrix = fit_directional_shadow([0.45, -1.0, 0.35], &bounds).unwrap();
    for corner in bounds.corners() {
        let [x, y, z] = project(matrix, corner);
        assert!(
            x.abs() <= 1.0 && y.abs() <= 1.0 && (0.0..=1.0).contains(&z),
            "角点 {corner:?} 落在阴影视锥外：{x} {y} {z}"
        );
    }
}

#[test]
fn shadow_depth_orders_by_distance_to_the_light() {
    let bounds = Bounds {
        min: [-5.0, -5.0, -5.0],
        max: [5.0, 5.0, 5.0],
    };
    let matrix = fit_directional_shadow([0.0, -1.0, 0.0], &bounds).unwrap();
    let top = project(matrix, [0.0, 5.0, 0.0])[2];
    let bottom = project(matrix, [0.0, -5.0, 0.0])[2];
    assert!(
        top < bottom,
        "离光源更近的点深度必须更小：{top} vs {bottom}"
    );
}

#[test]
fn zero_direction_degrades_to_straight_down() {
    let bounds = Bounds {
        min: [-1.0; 3],
        max: [1.0; 3],
    };
    let matrix = fit_directional_shadow([0.0, 0.0, 0.0], &bounds).unwrap();
    let top = project(matrix, [0.0, 1.0, 0.0])[2];
    let bottom = project(matrix, [0.0, -1.0, 0.0])[2];
    assert!(top < bottom, "零方向退化成垂直向下：{top} vs {bottom}");
}

#[test]
fn caster_matrices_follow_batch_order_even_with_a_missing_mesh() {
    use crate::shadow_skin::CasterBatch;
    use xgc_world::{GlobalTransform, MeshRenderer, World};

    let mut world = World::new();
    for (i, model) in ["b", "a", "a", "missing", "b"].iter().enumerate() {
        world.spawn((
            GlobalTransform {
                position: [i as f32, 0., 0.],
                ..Default::default()
            },
            MeshRenderer {
                model: model.to_string(),
            },
        ));
    }
    let list = crate::draw::build_draw_list(&world);
    let mut batches: Vec<_> = [0..1, 1..3, 4..5]
        .into_iter()
        .map(|slots| CasterBatch {
            mesh_key: list.items[slots.start as usize].model.clone(),
            slots,
            palette: None,
        })
        .collect();
    let mut bytes = Vec::new();
    super::pack_casters(&mut batches, &list.items, &mut bytes, None);
    assert_eq!(batches.len(), 2);
    assert_eq!(batches[0].slots, 0..2);
    assert_eq!(batches[1].slots, 2..4);
    let x: Vec<_> = bytes
        .chunks_exact(64)
        .take(4)
        .map(|record| f32::from_le_bytes(record[48..52].try_into().unwrap()))
        .collect();
    assert_eq!(x, [1., 2., 0., 4.]);
}

#[test]
fn caster_groups_preserve_model_and_task_boundaries_when_reused() {
    use crate::{draw::build_draw_list, frame_color::compose_colors, MeshCache};
    use xgc_world::{GlobalTransform, MeshRenderer, World};

    let mut world = World::new();
    for model in ["builtin://cube", "builtin://cylinder"] {
        world.spawn((
            GlobalTransform::default(),
            MeshRenderer {
                model: model.into(),
            },
        ));
    }
    let mut meshes = MeshCache::new(".");
    let mut list = build_draw_list(&world);
    list.items = list.items.iter().cycle().take(2051).cloned().collect();
    let models = compose_colors(&mut meshes, &mut list, None, true).unwrap();
    let groups = models.rigid.as_ref().unwrap();
    assert_eq!((groups[0].len(), groups[1].len()), (1026, 1025));
    let mut packed = Vec::new();
    let mut casters = Vec::new();
    let mut chunks = Vec::new();
    for scale in [1024., -0.25] {
        for (i, item) in list.items.iter_mut().enumerate() {
            item.transform[0] = scale;
            item.transform[12] = i as f32 * scale;
            item.transform[13] = (i as f32).sin();
        }
        let mut expected = Vec::new();
        let mut scene = crate::shot::Bounds::EMPTY;
        for rows in groups {
            for part in rows.chunks(crate::visibility::CASTER_GROUP) {
                let mut chunk = crate::shot::Bounds::EMPTY;
                for &index in part {
                    let item = &list.items[index as usize];
                    let mesh = meshes.resident(&item.model).unwrap();
                    let local = crate::shot::Bounds::from_mesh(mesh).unwrap();
                    chunk.union(&local.transformed(item.transform));
                }
                expected.push(chunk);
                scene.union(&chunk);
            }
        }
        let result = models.pack_and_bound(
            &meshes,
            &list,
            (&mut packed, &mut casters),
            &mut chunks,
            &Default::default(),
            None,
        );
        assert_eq!(chunks, expected);
        assert_eq!(result, Some(scene));
    }
}

#[test]
fn mixed_rigid_groups_keep_transformed_bounds_and_matrix_order() {
    use crate::{draw::build_draw_list, frame_color::compose_colors, mesh::Mesh, MeshCache};
    use xgc_world::{GlobalTransform, MeshRenderer, World};

    let mut world = World::new();
    for (i, name) in ["triangle", "cube", "triangle", "cube", "cube"]
        .iter()
        .enumerate()
    {
        let (s, c) = (i as f32 * 0.33).sin_cos();
        world.spawn((
            GlobalTransform {
                position: [i as f32, -1., 2.],
                rotation: [0., s, 0., c],
                scale: [-1., 0.75, 2.],
            },
            MeshRenderer {
                model: format!("builtin://{name}"),
            },
        ));
    }
    let mut meshes = MeshCache::new(".");
    let mut list = build_draw_list(&world);
    let models = compose_colors(&mut meshes, &mut list, None, true).unwrap();
    let groups = models.rigid.as_deref().unwrap();
    assert_eq!(groups, [vec![0, 2], vec![1, 3, 4]]);
    for (i, item) in list.items.iter_mut().enumerate() {
        item.color = [i as f32 * 0.125, 0.25, 0.75, 1.];
        item.metallic = 0.625;
        item.roughness = 0.375;
        item.surface = [i as f32 + 1., -0.0];
    }
    let full = crate::shot::scene_bounds(&world, &mut meshes)
        .unwrap()
        .unwrap();
    let mut packed = Vec::new();
    let mut casters = vec![0xff; 6 * 64];
    let mut chunks = vec![crate::shot::Bounds::EMPTY; 7];
    assert_eq!(
        models.pack_and_bound(
            &meshes,
            &list,
            (&mut packed, &mut casters),
            &mut chunks,
            &Default::default(),
            None
        ),
        Some(full)
    );
    let mut reference = Vec::new();
    for group in groups {
        let mut bases = Vec::new();
        for &i in group {
            // 按着色器字段顺序独立构造期望值，避免测试与被测代码共用打包实现。
            let item = &list.items[i as usize];
            reference.extend(item.transform[12..].iter().flat_map(|x| x.to_le_bytes()));
            let fields = item.transform[..12]
                .iter()
                .chain(&item.color)
                .chain([&item.metallic, &item.roughness])
                .chain(&item.surface);
            bases.extend(fields.flat_map(|x| x.to_le_bytes()));
        }
        reference.extend(bases);
    }
    assert_eq!(packed, reference);
    assert_eq!(chunks.len(), 2);
    for (rows, chunk) in groups.iter().zip(&chunks) {
        for &slot in rows {
            let item = &list.items[slot as usize];
            let local =
                crate::shot::Bounds::from_mesh(meshes.resident(&item.model).unwrap()).unwrap();
            let bounds = local.transformed(item.transform);
            for axis in 0..3 {
                assert!(chunk.min[axis] <= bounds.min[axis] && chunk.max[axis] >= bounds.max[axis]);
            }
        }
    }
    let mut bytes = Vec::new();
    super::pack_casters(&mut Vec::new(), &list.items, &mut bytes, Some(groups));
    assert_eq!(casters, bytes);
    let mut invalid = list.clone();
    invalid.items[1].transform[15] = 0.;
    assert!(models
        .pack_and_bound(
            &meshes,
            &invalid,
            (&mut packed, &mut casters),
            &mut chunks,
            &Default::default(),
            None
        )
        .is_none());
    assert!(packed.is_empty() && casters.is_empty() && chunks.is_empty());
    let expected: Vec<_> = [0, 2, 1, 3, 4]
        .into_iter()
        .flat_map(|i| list.items[i].transform)
        .flat_map(f32::to_le_bytes)
        .collect();
    assert_eq!(bytes, expected);

    // 无缓存资格和模型自带形变两种情况都要交回逐项解析。
    assert!(compose_colors(&mut meshes, &mut list, None, false)
        .unwrap()
        .rigid
        .is_none());
    let mut mesh = Mesh::cube();
    mesh.morph = Some(crate::morph::MorphTargets {
        defaults: vec![1.],
        positions: vec![vec![[0., 3., 0.]; mesh.positions.len()]],
        ..Default::default()
    });
    assert!(meshes.insert_prefetched("deforming", mesh));
    list.items[1].model = "deforming".into();
    assert!(compose_colors(&mut meshes, &mut list, None, true)
        .unwrap()
        .rigid
        .is_none());
}
