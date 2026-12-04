//! 相机矩阵回归：active 相机、view-projection 中心与 near/far。

use xgc_render::{
    camera_view_projection, camera_view_projection_with_eye, shot_frame, transform_point, MeshCache,
};
use xgc_world::{Camera, GlobalTransform, Name, World};

fn camera_world(position: [f32; 3], active: bool) -> World {
    let mut world = World::new();
    world.spawn((
        GlobalTransform {
            position,
            ..GlobalTransform::default()
        },
        Camera {
            active,
            ..Camera::default()
        },
    ));
    world
}

#[test]
fn active_camera_projects_origin_to_center() {
    let world = camera_world([0.0, 0.0, 5.0], true);
    let matrix = camera_view_projection(&world, 16, 9).unwrap();
    let clip = transform_point(matrix, [0.0, 0.0, 0.0, 1.0]);
    assert!(clip[0].abs() < 1e-5, "{clip:?}");
    assert!(clip[1].abs() < 1e-5, "{clip:?}");
    assert!((clip[3] - 5.0).abs() < 1e-5, "{clip:?}");
    let depth = clip[2] / clip[3];
    assert!((0.0..=1.0).contains(&depth), "depth={depth}");
}

#[test]
fn inactive_or_camera_without_global_is_ignored() {
    let world = camera_world([0.0, 0.0, 5.0], false);
    assert!(camera_view_projection(&world, 16, 9).is_none());

    let mut world = World::new();
    world.spawn((Camera::default(),));
    assert!(camera_view_projection(&world, 16, 9).is_none());
}

#[test]
fn live_view_and_shot_choose_the_same_smallest_renderable_camera() {
    let mut world = World::new();
    world.spawn((Camera::default(),));
    world.spawn((
        Camera {
            active: false,
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let eye = [1.0, 2.0, 5.0];
    world.spawn((
        Camera::default(),
        GlobalTransform {
            position: eye,
            ..Default::default()
        },
        Name::default(),
    ));
    // 后出生的机位在更早创建的 archetype，扫描时会先遇到。
    world.spawn((
        Camera::default(),
        GlobalTransform {
            position: [0.0, 0.0, 20.0],
            ..Default::default()
        },
    ));
    let (_, game_eye) = camera_view_projection_with_eye(&world, 1280, 720).unwrap();
    let shot = shot_frame(&world, &mut MeshCache::new("."), 1280, 720).unwrap();
    assert_eq!(game_eye, eye);
    assert_eq!(shot.camera.eye, eye);
}
