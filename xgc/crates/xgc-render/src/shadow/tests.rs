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
    super::pack_casters(&mut batches, &list.items, &mut bytes);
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
