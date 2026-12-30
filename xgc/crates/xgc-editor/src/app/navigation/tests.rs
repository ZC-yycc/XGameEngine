//! 以世界里的实际尺寸和位置检验取景，不能只检查按键是否触发。
use super::*;
use crate::{gizmo::project, scratch::Scratch, EditorState};
use std::{fs, path::Path};
use xgc_world::{GlobalTransform, MeshRenderer, Parent};

pub(super) fn apply_focus(app: &mut EditorApp<'_>, size: [u32; 2]) {
    let mut renderer = Renderer::new(app.viewport_meshes());
    app.orbit
        .apply_focus(&app.state, &mut app.tree, &mut renderer, size)
        .unwrap();
}

fn showcase() -> (Scratch, EditorApp<'static>) {
    let scratch = Scratch::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let path = scratch.0.join("showcase.json");
    fs::copy(source.join("scenes/showcase.json"), &path).unwrap();
    for file in [
        "Fox.gltf",
        "Fox.gltf.meta",
        "Fox.bin",
        "Texture.png",
        "Box.glb",
        "Box.glb.meta",
    ] {
        fs::copy(source.join("Resources").join(file), scratch.0.join(file)).unwrap();
    }
    let state = EditorState::load(&path, false).unwrap();
    (scratch, EditorApp::new(state, Default::default()))
}

fn check_fit(orbit: &Orbit, size: [u32; 2], bounds: Bounds) {
    let view = orbit.view(size).0;
    let [w, h] = size.map(|n| n as f32);
    let mut span = egui::Rect::NOTHING;
    for point in bounds.corners() {
        let p = project(view, point, [w, h])
            .unwrap_or_else(|| panic!("目标被前后裁剪面截断 {point:?}"));
        let uv = egui::pos2(p.x / w, p.y / h);
        assert!(
            (0.02..0.98).contains(&uv.x) && (0.02..0.98).contains(&uv.y),
            "目标越出视口或紧贴边缘 {size:?} {point:?} {uv:?}"
        );
        span.extend_with(uv);
    }
    assert!(
        span.size().max_elem() > 0.5,
        "目标占屏过小 {size:?} {span:?}"
    );
}

#[test]
fn focus_includes_pillar_descendants_and_excludes_siblings() {
    let (_scratch, mut app) = showcase();
    for (id, bounds) in [
        (
            22,
            Bounds {
                min: [-9.5, 0., -0.5],
                max: [-8.5, 3.2, 0.5],
            },
        ),
        (
            24,
            Bounds {
                min: [-9.3, 2.6, -0.3],
                max: [-8.7, 3.2, 0.3],
            },
        ),
    ] {
        app.state.select(Some(EntityId::from_raw(id)));
        app.focus_selection();
        apply_focus(&mut app, [800, 580]);
        check_fit(&app.orbit, [800, 580], bounds);
    }
}

#[test]
fn picking_hits_fox_without_an_index_buffer_before_the_ground() {
    let (_scratch, app) = showcase();
    let mut renderer = Renderer::new(app.viewport_meshes());
    let view = app.orbit.view([727, 580]);
    // Fox 的 Walk 首帧，躯干投影下面还有 Ground。模型按顶点顺序绘制三角形。
    let p = project(view.0, [0., 0.53, 1.8], [1., 1.]).unwrap();
    let hit = renderer
        .pick(
            app.state.world(),
            view,
            [2. * p.x - 1., 1. - 2. * p.y],
            |_| true,
        )
        .unwrap();
    assert_eq!(hit.map(|v| v.entity), Some(EntityId::from_raw(25)));
}

#[test]
fn focus_on_fox_respects_model_units_and_pivot() {
    let (_scratch, mut app) = showcase();
    app.state.select(Some(EntityId::from_raw(25)));
    app.focus_selection();
    apply_focus(&mut app, [800, 580]);
    // Fox 的轴心接近地面，Walk 起始姿态的身躯在轴心上方。
    assert!(
        (0.25..0.55).contains(&app.orbit.pose.center[1]),
        "Fox 中心 {:?}",
        app.orbit.pose.center
    );
    assert!(
        app.orbit.pose.radius > 1. && app.orbit.pose.radius < 4.,
        "Fox 距离 {}",
        app.orbit.pose.radius
    );
}

#[test]
fn empty_parent_frames_only_its_own_geometry_in_narrow_and_wide_views() {
    let mut world = World::new();
    let key = world.spawn(());
    let root = world.entity(key).unwrap();
    world.spawn((
        Parent { entity: root },
        GlobalTransform {
            position: [8., 2., 4.],
            scale: [12., 2., 1.],
            ..Default::default()
        },
        MeshRenderer {
            model: "builtin://cube".into(),
        },
    ));
    world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "missing.glb".into(),
        },
    ));
    let mut app = EditorApp::new(EditorState::new(world), Default::default());
    app.state.select(Some(root));
    app.object_query = root.to_string();
    app.orbit.pose.yaw = -0.4;
    app.orbit.pose.elevation = 0.55;
    let bounds = Bounds {
        min: [2., 1., 3.5],
        max: [14., 3., 4.5],
    };
    for size in [[320, 800], [1600, 540]] {
        app.focus_selection();
        apply_focus(&mut app, size);
        assert_eq!(app.orbit.pose.center, bounds.center());
        check_fit(&app.orbit, size, bounds);
    }
}

#[test]
fn focusing_geometry_and_camera_preserves_world_dirty_state_and_redo() {
    let mut app = EditorApp::new(EditorState::demo(), Default::default());
    let camera = app.state.world().active_camera().unwrap().0;
    let mesh = app.state.entities()[1].id;
    let moved = [7., 2., -1.];
    app.state.checkpoint();
    app.state.set_entity_position(mesh, moved).unwrap();
    assert!(app.state.undo().unwrap());
    let before = app.state.world().world_data();
    let dirty = app.state.is_dirty();
    assert!(app.state.can_redo());

    app.state.select(Some(mesh));
    app.focus_selection();
    apply_focus(&mut app, [800, 580]);
    let distance = app.orbit.pose.radius;
    app.state.select(Some(camera));
    app.focus_selection();
    apply_focus(&mut app, [800, 580]);
    assert_eq!(app.orbit.pose.center, [0., 0., 5.]);
    assert_eq!(app.orbit.pose.radius, distance);
    assert_eq!(app.state.world().world_data(), before);
    assert_eq!(app.state.is_dirty(), dirty);
    assert!(!app.state.can_undo());
    assert!(app.state.redo().unwrap());
    assert_eq!(app.state.entity_position(mesh), Some(moved));
}

#[test]
fn scene_navigation_all_six_views_share_projection_rays_and_zoom() {
    let mut orbit = Orbit::from_world(EditorState::demo().world());
    let size = [932, 578];
    let original = orbit.view(size);
    for axis in 0..3 {
        for sign in [1., -1.] {
            orbit.align(axis, sign);
            let (m, eye) = orbit.view(size);
            let center = orbit.pose.center;
            let distance = orbit.pose.radius;
            let check_axis = |p: [f32; 3]| {
                for i in 0..3 {
                    if i != axis {
                        assert!((p[i] - center[i]).abs() < 0.0001);
                    }
                }
            };
            check_axis(eye);
            let [near, far] = xgc_render::view_segment(m, [0., 0.]).unwrap();
            check_axis(near);
            assert!((near[axis] - far[axis]) * sign > 1.);
            let [a, b] = xgc_render::view_segment(m, [0.75, -0.3]).unwrap();
            for i in 0..3 {
                assert!(((a[i] - near[i]) - (b[i] - far[i])).abs() < 0.001);
            }
            let radius = distance * 0.4;
            orbit.frame_bounds(
                Bounds {
                    min: center.map(|c| c - radius),
                    max: center.map(|c| c + radius),
                },
                size,
            );
            check_fit(
                &orbit,
                size,
                Bounds {
                    min: center.map(|c| c - radius),
                    max: center.map(|c| c + radius),
                },
            );
            orbit.revisit(false);
            assert_eq!(orbit.view(size), original);
        }
    }
    assert!(!orbit.has_previous());
}

#[test]
fn selection_focus_frames_multiple_branches_cancels_stale_and_ignores_duplicates() {
    let (_tmp, mut app) = showcase();
    let ids = [13, 14, 22].map(EntityId::from_raw);
    let size = [800, 580];
    app.state.select_many(ids.to_vec());
    let before = app.orbit.view(size);
    app.focus_selection();
    app.state.select_many(ids[..2].to_vec());
    apply_focus(&mut app, size);
    assert_eq!(app.orbit.view(size), before);
    app.state.select_many(ids.to_vec());
    let mut renderer = Renderer::new(app.viewport_meshes());
    let bounds = renderer
        .selection_bounds(
            app.state.world(),
            &[13, 14, 15, 22, 23, 24].map(EntityId::from_raw),
        )
        .unwrap()
        .unwrap();
    app.focus_selection();
    apply_focus(&mut app, size);
    check_fit(&app.orbit, size, bounds);
    assert!(!app.state.can_undo() && !app.state.is_dirty());
}
