//! 首帧只允许重建层级的派生值。用实际场景验证磁盘边界，用静态子集隔离玩法与遮挡。

use super::{picking::SceneRay, EditorState, EntityId, Renderer};
use crate::fixtures::{showcase, static_project, CHILDREN, SCENE};
use crate::gizmo::{project, Guide};
use crate::scratch::Scratch;
use crate::transform_ops::drag::{Gizmo, GizmoMode};
use serde_json::json;
use std::fs;
use xgc_agent::Agent;
use xgc_render::MeshCache;
use xgc_store::save_world;
use xgc_world::{Camera, GlobalTransform, World};

/// 使用与原生文档共用的视图，核对观察点及视角。创建视图不能写回场景相机。
pub(crate) fn assert_camera(state: &mut EditorState) {
    let before = state.world().world_data();
    let (_, camera, pose) = state.world().active_camera().unwrap();
    let fov = camera.fov_y_deg.clamp(5., 150.).to_radians();
    let position = pose.position;
    let orbit = &state.scene_view().unwrap().orbit;
    assert!((orbit.pose.fov - fov).abs() < 1e-6);
    let (_, eye) = orbit.view([1280, 720]);
    assert!(
        eye.into_iter()
            .zip(position)
            .all(|(a, b)| (a - b).abs() < 1e-4),
        "{eye:?} != {position:?}"
    );
    assert_eq!(state.world().world_data(), before);
}

pub(crate) fn assert_children(world: &World, dx: f32) {
    for (raw, [x, y, z]) in CHILDREN {
        let key = world.key(EntityId::from_raw(raw)).unwrap();
        let pose = world.get::<GlobalTransform>(key).unwrap();
        let expected = [x + dx, y, z];
        assert!(
            pose.position
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-5),
            "实体 {raw} 世界坐标 {:?}，期望 {expected:?}",
            pose.position
        );
        if raw == 15 {
            assert!((pose.scale[0] - 0.48).abs() < 1e-5);
        }
    }
}

#[test]
fn readonly_showcase_rebuilds_only_derived_poses() {
    let scratch = Scratch::new();
    let path = scratch.0.join(SCENE);
    fs::copy(showcase(), &path).unwrap();
    let original = fs::read(&path).unwrap();
    let data = xgc_store::decode_world_json(&original).unwrap();
    let mut state = EditorState::open_snapshot(&path).unwrap();
    assert_camera(&mut state);
    assert_children(state.world(), 0.);
    assert_eq!(state.world().revision(), data.revision);
    for entity in &data.entities {
        assert_eq!(
            state.world().entity_revision(entity.id),
            Some(entity.revision)
        );
    }
    assert!(!state.is_dirty() && !state.can_undo() && !state.can_redo());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
}

#[test]
fn opening_an_unparented_camera_without_a_local_pose_keeps_its_position() {
    let scratch = Scratch::new();
    let path = scratch.0.join("camera.json");
    let mut world = World::new();
    let pose = GlobalTransform {
        position: [3., 5., 7.],
        ..Default::default()
    };
    world.spawn((Camera::default(), pose));
    save_world(&path, &world.world_data()).unwrap();
    let mut state = EditorState::open(&path).unwrap();
    assert_camera(&mut state);
    assert_eq!(state.world().active_camera().unwrap().2, pose);
    assert_eq!(state.world().world_data(), world.world_data());
}

#[test]
fn demo_camera_and_mesh_match_after_reopening_and_play() {
    let scratch = Scratch::new();
    let path = scratch.0.join("demo.json");
    let mut demo = EditorState::demo();
    let expected = demo.world().world_data();
    let camera = demo.world().active_camera().unwrap().2;
    demo.save_as(&path).unwrap();
    let mut state = EditorState::open(&path).unwrap();
    assert_camera(&mut state);
    assert_eq!(state.world().active_camera().unwrap().2, camera);
    assert_eq!(state.world().world_data(), expected);
    state.play(Default::default()).unwrap();
    state.pause();
    state.step().unwrap().unwrap();
    assert_eq!(state.world().active_camera().unwrap().2, camera);
}

#[test]
fn agent_file_load_matches_editor_and_keeps_snapshot_restore_exact() {
    let scratch = Scratch::new();
    let path = scratch.0.join(SCENE);
    fs::copy(showcase(), &path).unwrap();
    let mut state = EditorState::open(&path).unwrap();
    assert_camera(&mut state);
    assert_agent(&path, &state);
}

pub(crate) fn assert_agent(path: &std::path::Path, state: &EditorState) {
    let original = fs::read(path).unwrap();
    let mut agent = Agent::new();
    let request = json!({"id":1,"method":"world.load","params":{"path":path}});
    let response = agent.handle_line(&request.to_string()).unwrap();
    assert!(response.contains("\"result\""), "{response}");
    assert_children(agent.world(), 0.);
    assert_eq!(agent.world().world_data(), state.world().world_data());
    let data = xgc_store::decode_world_json(&original).unwrap();
    let mut exact = World::new();
    exact.restore_world_data(&data).unwrap();
    let request = json!({"id":2,"method":"world.restore","params":{"data":data}});
    let response = agent.handle_line(&request.to_string()).unwrap();
    assert!(response.contains("\"result\""), "{response}");
    assert_eq!(agent.world().world_data(), exact.world_data());
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn scene_switch_undo_save_and_first_play_step_agree() {
    let scratch = static_project();
    let path = scratch.0.join(SCENE);
    let mut state = EditorState::open(&scratch.0).unwrap();
    switch_and_save(&mut state, &path);
    let mut state = EditorState::open(&path).unwrap();
    assert_camera(&mut state);
    assert_children(state.world(), 2.);
    state.play(Default::default()).unwrap();
    state.pause();
    assert_eq!(state.step().unwrap().unwrap().frame, 0);
    assert_children(state.world(), 2.);
}

pub(crate) fn switch_and_save(state: &mut EditorState, path: &std::path::Path) {
    let original = fs::read(path).unwrap();
    state.open_scene("empty.json").unwrap();
    state.open_scene(SCENE).unwrap();
    assert_camera(state);
    assert_children(state.world(), 0.);
    assert!(!state.is_dirty() && !state.can_undo());
    let before = state.world().world_data();
    state.checkpoint();
    for (raw, x) in [(13, -5.), (22, -9.)] {
        state
            .set_entity_position(EntityId::from_raw(raw), [x + 2., 0.5, 0.])
            .unwrap();
    }
    assert_children(state.world(), 2.);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert_eq!(fs::read(path).unwrap(), original);
    assert!(state.redo().unwrap());
    state.save().unwrap();
}

#[test]
fn viewport_pick_and_gizmo_match_both_branches_before_play() {
    let scratch = static_project();
    let mut state = EditorState::open_snapshot(&scratch.0).unwrap();
    assert_camera(&mut state);
    let meshes = MeshCache::with_assets(state.asset_paths());
    let mut renderer = Renderer::new(meshes);
    for width in [1280, 1440, 1920] {
        check_projection(&mut state, &mut renderer, [0.; 2], [width, 720]);
    }

    // 再用原场景相机和真实模型复核，避免只在替换过网格的隔离场景通过。
    let scratch = Scratch::new();
    let path = scratch.0.join(SCENE);
    fs::copy(showcase(), &path).unwrap();
    let mut state = EditorState::open_snapshot(&path).unwrap();
    assert_camera(&mut state);
    let root = showcase().parent().unwrap().parent().unwrap();
    let meshes = MeshCache::with_assets(xgc_host::asset_paths(Some(root), &[]));
    let mut renderer = Renderer::new(meshes);
    for width in [1280, 1440, 1920] {
        check_projection(&mut state, &mut renderer, [0.; 2], [width, 720]);
    }
}

/// 用两个父分支的已知世界坐标作为独立参照。射线和手柄均接收客户区坐标。
pub(crate) fn check_projection(
    state: &mut EditorState,
    renderer: &mut Renderer,
    min: [f32; 2],
    size: [u32; 2],
) -> [[f32; 2]; 4] {
    state
        .with_scene_view(|state, view| {
            let orbit = &view.orbit;
            let matrix = orbit.view(size).0;
            let extent = size.map(|x| x as f32);
            CHILDREN.map(|(raw, position)| {
                let id = EntityId::from_raw(raw);
                let pixel = project(matrix, position, extent).unwrap();
                let point = [min[0] + pixel[0], min[1] + pixel[1]];
                let ray = SceneRay::new(orbit, size, min, extent, point).unwrap();
                assert!(ray.ndc.iter().all(|n| n.abs() < 1.));
                let hit = ray.hit(state, renderer, view.flags()).unwrap();
                assert_eq!(
                    hit.map(|h| h.entity),
                    Some(id),
                    "视口 {size:?} 未命中实体 {raw}"
                );

                let center = state.entity_position(id).unwrap();
                let world = state.world();
                let pose = world
                    .get::<GlobalTransform>(world.key(id).unwrap())
                    .unwrap();
                let length = orbit.handle_length(matrix, center, extent[1]);
                let gizmo = Gizmo::new(GizmoMode::Scale, false, *pose, center, length);
                let mut origin = None;
                let handle = gizmo
                    .guides(matrix, min, extent, Some(point), |guide| {
                        if let Guide::Center { origin: p, hovered } = guide {
                            assert!(hovered);
                            origin = Some(p);
                        }
                    })
                    .unwrap();
                assert_eq!(handle.axis, None);
                let [x, y] = origin.unwrap();
                assert!((x - point[0]).hypot(y - point[1]) < 0.01);
                point
            })
        })
        .unwrap()
}
