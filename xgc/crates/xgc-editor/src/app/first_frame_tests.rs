//! 首帧只允许重建层级的派生值。用实际场景验证磁盘边界，用静态子集隔离玩法与遮挡。

use super::{project, EditorApp, EditorState, EntityId, Renderer};
use crate::scratch::Scratch;
use serde_json::json;
use std::{fs, path::Path};
use xgc_agent::Agent;
use xgc_store::{save_project, save_world, ProjectContent, ProjectManifest, SceneCatalog};
use xgc_world::{Camera, GlobalTransform, MeshRenderer, Transform, World};

const SCENE: &str = "showcase.json";
const CHILDREN: [(u64, [f32; 3]); 4] = [
    (14, [-5., 1.55, 0.]),
    (15, [-5., 2.35, 0.]),
    (23, [-9., 1.7, 0.]),
    (24, [-9., 2.9, 0.]),
];

fn showcase() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../projects/XGame/scenes/showcase.json"
    ))
}

fn assert_children(world: &World, dx: f32) {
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
    let state = EditorState::load(&path, false).unwrap();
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
    let state = EditorState::open(&path).unwrap();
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
    let original = fs::read(&path).unwrap();
    let mut agent = Agent::new();
    let request = json!({"id":1,"method":"world.load","params":{"path":path}});
    let response = agent.handle_line(&request.to_string()).unwrap();
    assert!(response.contains("\"result\""), "{response}");
    assert_children(agent.world(), 0.);
    let state = EditorState::open(&path).unwrap();
    assert_eq!(agent.world().world_data(), state.world().world_data());
    let data = xgc_store::decode_world_json(&original).unwrap();
    let mut exact = World::new();
    exact.restore_world_data(&data).unwrap();
    let request = json!({"id":2,"method":"world.restore","params":{"data":data}});
    let response = agent.handle_line(&request.to_string()).unwrap();
    assert!(response.contains("\"result\""), "{response}");
    assert_eq!(agent.world().world_data(), exact.world_data());
    assert_eq!(fs::read(&path).unwrap(), original);
}

pub(super) fn static_project() -> Scratch {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let mut data = xgc_store::load_world(showcase()).unwrap();
    data.entities
        .retain(|e| matches!(e.id.raw(), 13..=15 | 22..=24));
    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    // 不依赖项目清单、外部模型或 DLL。特意留下过期全局值，即使示例日后重存也能回归。
    for (raw, _) in CHILDREN {
        let key = world.key(EntityId::from_raw(raw)).unwrap();
        *world.get_mut::<GlobalTransform>(key).unwrap() = GlobalTransform::default();
    }
    for raw in 22..=24 {
        let key = world.key(EntityId::from_raw(raw)).unwrap();
        world.get_mut::<MeshRenderer>(key).unwrap().model = "builtin://cube".into();
    }
    let camera = Transform {
        position: [-7., 1.5, 6.],
        ..Default::default()
    };
    world.spawn((
        Camera::default(),
        camera,
        GlobalTransform::from_local(&camera),
    ));
    save_world(&root.join(SCENE), &world.world_data()).unwrap();
    save_world(&root.join("empty.json"), &World::new().world_data()).unwrap();
    save_project(
        &root.join("project.xgc"),
        &ProjectManifest {
            format_version: xgc_store::PROJECT_FORMAT_VERSION,
            game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
            name: "首帧".into(),
            next_entity_id: world.next_entity_id().raw(),
            scene_catalog: SceneCatalog::from_world_paths(SCENE, [SCENE, "empty.json"]),
            content: ProjectContent {
                models: "Resources".into(),
                textures: "Resources".into(),
                audio: "Resources".into(),
                shaders: None,
                prefabs: "Prefabs".into(),
                scripts: "Scripts".into(),
            },
            native_plugins: vec![],
            search_paths: vec![],
            input: None,
            render: Default::default(),
            quality: Default::default(),
            layers: Default::default(),
        },
    )
    .unwrap();
    scratch
}

#[test]
fn scene_switch_undo_save_and_first_play_step_agree() {
    let scratch = static_project();
    let path = scratch.0.join(SCENE);
    let original = fs::read(&path).unwrap();
    let mut state = EditorState::open(&scratch.0).unwrap();
    state.open_scene("empty.json").unwrap();
    state.open_scene(SCENE).unwrap();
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
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(state.redo().unwrap());
    state.save().unwrap();
    let mut state = EditorState::open(&path).unwrap();
    assert_children(state.world(), 2.);
    state.play(Default::default()).unwrap();
    state.pause();
    assert_eq!(state.step().unwrap().unwrap().frame, 0);
    assert_children(state.world(), 2.);
}

#[test]
fn viewport_pick_and_gizmo_match_both_branches_before_play() {
    let scratch = static_project();
    let state = EditorState::load(&scratch.0, false).unwrap();
    let app = EditorApp::new(state, Default::default());
    check_projection(&app, Renderer::new(app.viewport_meshes()));

    // 再用原场景相机和真实模型复核，避免只在替换过网格的隔离场景通过。
    let scratch = Scratch::new();
    let path = scratch.0.join(SCENE);
    fs::copy(showcase(), &path).unwrap();
    let app = EditorApp::new(EditorState::load(&path, false).unwrap(), Default::default());
    let root = showcase().parent().unwrap().parent().unwrap();
    let meshes = super::MeshCache::with_assets(xgc_host::asset_paths(Some(root), &[]));
    check_projection(&app, Renderer::new(meshes));
}

fn check_projection(app: &EditorApp<'_>, mut renderer: Renderer) {
    for width in [1280, 1440, 1920] {
        let view = app.orbit.view([width, 720]);
        let size = [width as f32, 720.];
        for (raw, position) in CHILDREN {
            let id = EntityId::from_raw(raw);
            let pixel = project(view.0, position, size).unwrap();
            let ndc = [pixel[0] * 2. / size[0] - 1., 1. - pixel[1] * 2. / size[1]];
            assert!(ndc.iter().all(|v| v.abs() < 1.));
            assert_eq!(
                renderer
                    .pick(app.state.world(), view, ndc, |_| true)
                    .unwrap()
                    .map(|v| v.entity),
                Some(id),
                "宽 {width} 的视口未命中实体 {raw}"
            );
            let handle = project(view.0, app.state.entity_position(id).unwrap(), size).unwrap();
            assert!((handle[0] - pixel[0]).hypot(handle[1] - pixel[1]) < 0.01);
        }
    }
}
