//! 以世界里的实际尺寸和位置检验取景，不能只检查按键是否触发。
use super::*;
use crate::{gizmo::project, scratch::Scratch, EditorState};
use std::{fs, path::Path};
use xgc_world::{GlobalTransform, MeshRenderer, Parent};

use super::{
    flags::{Column, SceneFlags},
    picking::SceneRay,
};
use xgc_render::MeshCache;

struct Fixture {
    state: EditorState,
    orbit: Orbit,
}

impl Fixture {
    fn new(state: EditorState) -> Self {
        let orbit = Orbit::from_world(state.world());
        Self { state, orbit }
    }
}

fn apply_focus(app: &mut Fixture, size: [u32; 2]) {
    let mut renderer = Renderer::new(MeshCache::with_assets(app.state.asset_paths()));
    let mut rows = Vec::new();
    crate::hierarchy::rebuild(&mut rows, app.state.world());
    app.orbit
        .apply_focus(&app.state, &mut renderer, size, || &rows)
        .unwrap();
}

fn showcase() -> (Scratch, Fixture) {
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
    (scratch, Fixture::new(state))
}

fn check_fit(orbit: &Orbit, size: [u32; 2], bounds: Bounds) {
    let view = orbit.view(size).0;
    let [w, h] = size.map(|n| n as f32);
    let (mut min, mut max) = ([1_f32; 2], [0_f32; 2]);
    for point in bounds.corners() {
        let [x, y] = project(view, point, [w, h])
            .unwrap_or_else(|| panic!("目标被前后裁剪面截断 {point:?}"));
        let uv = [x / w, y / h];
        for axis in 0..2 {
            assert!(
                (0.02..0.98).contains(&uv[axis]),
                "目标越出视口或紧贴边缘 {size:?} {point:?} {uv:?}"
            );
            min[axis] = min[axis].min(uv[axis]);
            max[axis] = max[axis].max(uv[axis]);
        }
    }
    assert!(
        (0..2).any(|i| max[i] - min[i] > 0.5),
        "目标占屏过小 {size:?} {min:?} {max:?}"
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
        app.orbit.focus_selection(&app.state);
        apply_focus(&mut app, [800, 580]);
        check_fit(&app.orbit, [800, 580], bounds);
    }
}

#[test]
fn picking_hits_fox_without_an_index_buffer_before_the_ground() {
    let (_scratch, app) = showcase();
    let mut renderer = Renderer::new(MeshCache::with_assets(app.state.asset_paths()));
    let view = app.orbit.view([727, 580]);
    // Fox 的 Walk 首帧，躯干投影下面还有 Ground。模型按顶点顺序绘制三角形。
    let p = project(view.0, [0., 0.53, 1.8], [1., 1.]).unwrap();
    let hit = renderer
        .pick(
            app.state.world(),
            view,
            [2. * p[0] - 1., 1. - 2. * p[1]],
            |_| true,
        )
        .unwrap();
    assert_eq!(hit.map(|v| v.entity), Some(EntityId::from_raw(25)));
}

#[test]
fn focus_on_fox_respects_model_units_and_pivot() {
    let (_scratch, mut app) = showcase();
    app.state.select(Some(EntityId::from_raw(25)));
    app.orbit.focus_selection(&app.state);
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
    let mut app = Fixture::new(EditorState::new(world));
    app.state.select(Some(root));
    app.orbit.pose.yaw = -0.4;
    app.orbit.pose.elevation = 0.55;
    let bounds = Bounds {
        min: [2., 1., 3.5],
        max: [14., 3., 4.5],
    };
    for size in [[320, 800], [1600, 540]] {
        app.orbit.focus_selection(&app.state);
        apply_focus(&mut app, size);
        assert_eq!(app.orbit.pose.center, bounds.center());
        check_fit(&app.orbit, size, bounds);
    }
}

#[test]
fn focusing_geometry_and_camera_preserves_world_dirty_state_and_redo() {
    let mut app = Fixture::new(EditorState::demo());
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
    app.orbit.focus_selection(&app.state);
    apply_focus(&mut app, [800, 580]);
    let distance = app.orbit.pose.radius;
    app.state.select(Some(camera));
    app.orbit.focus_selection(&app.state);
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
fn merged_focus_frames_selected_subtrees_once_and_ignores_an_outdated_selection() {
    let (_scratch, mut app) = showcase();
    let size = [820, 562];
    let ids = [13, 14, 22].map(EntityId::from_raw);
    let before = app.orbit.view(size);
    app.state.select_many(ids.to_vec());
    app.orbit.focus_selection(&app.state);
    app.state.select_many(ids[..2].to_vec());
    apply_focus(&mut app, size);
    assert_eq!(app.orbit.view(size), before);
    app.state.select_many(ids.to_vec());
    app.orbit.focus_selection(&app.state);
    apply_focus(&mut app, size);
    let mut renderer = Renderer::new(MeshCache::with_assets(app.state.asset_paths()));
    let bounds = renderer
        .selection_bounds(
            app.state.world(),
            &[13, 14, 15, 22, 23, 24].map(EntityId::from_raw),
        )
        .unwrap()
        .unwrap();
    assert_eq!(app.orbit.pose.center, bounds.center());
    check_fit(&app.orbit, size, bounds);
    assert!(!app.state.can_undo() && !app.state.is_dirty());
}

#[test]
fn focus_cannot_jump_to_a_reselected_entity_from_an_earlier_request() {
    let (_scratch, mut app) = showcase();
    let size = [800, 580];
    let before = app.orbit.view(size);
    let id = EntityId::from_raw(22);
    app.state.select(Some(id));
    app.orbit.focus_selection(&app.state);
    app.state.select(None);
    app.state.select(Some(id));
    apply_focus(&mut app, size);
    assert_eq!(app.orbit.view(size), before);
    assert!(!app.orbit.has_previous());
}

#[test]
fn zero_area_layout_does_not_consume_a_pending_focus() {
    let (_scratch, mut app) = showcase();
    let size = [800, 580];
    let before = app.orbit.view(size);
    app.state.select(Some(EntityId::from_raw(22)));
    app.orbit.focus_selection(&app.state);
    apply_focus(&mut app, [0, 580]);
    assert_eq!(app.orbit.view(size), before);
    apply_focus(&mut app, size);
    assert_ne!(app.orbit.view(size), before);
}

#[test]
fn scene_pixel_selects_the_nearest_pickable_object_at_different_pixel_scales() {
    let (_scratch, mut app) = showcase();
    let mut renderer = Renderer::new(MeshCache::with_assets(app.state.asset_paths()));
    let mut rows = Vec::new();
    crate::hierarchy::rebuild(&mut rows, app.state.world());
    let mut flags = SceneFlags::default();
    let spinner = EntityId::from_raw(16);
    let ground = EntityId::from_raw(12);
    let world = app.state.world().world_data();
    for size in [[800, 450], [1200, 675], [1600, 900]] {
        let min = [137., 51.];
        let extent = [800., 450.];
        let xy = project(app.orbit.view(size).0, [0., 1., 0.], extent).unwrap();
        let pos = [xy[0] + min[0], xy[1] + min[1]];
        let ray = SceneRay::new(&app.orbit, size, min, extent, pos).unwrap();
        for col in [Column::Picking, Column::Visibility] {
            for expected in [spinner, ground] {
                let surface = ray.hit(&app.state, &mut renderer, &flags).unwrap().unwrap();
                assert_eq!(surface.entity, expected);
                assert_eq!(
                    ray.select(&mut app.state, &mut renderer, &flags).unwrap(),
                    Some(expected)
                );
                assert_eq!(app.state.selected(), Some(expected));
                flags.toggle(spinner, col, &rows);
            }
        }
    }
    assert_eq!(app.state.world().world_data(), world);
    assert!(!app.state.can_undo() && !app.state.is_dirty());
}

#[test]
fn background_clears_selection_but_an_invalid_surface_cannot_start_a_pick() {
    let mut app = Fixture::new(EditorState::demo());
    let original = app.state.entities()[1].id;
    let mut renderer = Renderer::new(MeshCache::with_assets(app.state.asset_paths()));
    let flags = SceneFlags::default();
    let world = app.state.world().world_data();
    let ray = |p| SceneRay::new(&app.orbit, [800, 450], [200., 100.], [400., 225.], p);
    ray([400., 212.5])
        .unwrap()
        .select(&mut app.state, &mut renderer, &flags)
        .unwrap();
    assert_eq!(app.state.selected(), Some(original));
    for pos in [[199., 200.], [300., 326.], [f32::NAN, 200.]] {
        assert!(ray(pos).is_none());
    }
    assert!(SceneRay::new(&app.orbit, [0, 450], [0.; 2], [400., 225.], [1., 1.]).is_none());
    assert!(SceneRay::new(&app.orbit, [800, 450], [0.; 2], [400., 0.], [1., 0.]).is_none());
    assert_eq!(app.state.selected(), Some(original));
    ray([201., 101.])
        .unwrap()
        .select(&mut app.state, &mut renderer, &flags)
        .unwrap();
    assert_eq!(app.state.selected(), None);
    assert_eq!(app.state.world().world_data(), world);
    assert!(!app.state.can_undo());
}

#[test]
fn branch_masks_keep_child_choices_across_parent_visibility_and_play_worlds() {
    let id = EntityId::from_raw;
    let mut flags = SceneFlags::default();
    let rows = [
        (id(1), 0, true),
        (id(2), 1, true),
        (id(3), 2, false),
        (id(4), 0, false),
    ];
    flags.toggle(id(2), Column::Visibility, &rows);
    flags.toggle(id(1), Column::Visibility, &rows);
    flags.toggle(id(1), Column::Picking, &rows);
    assert!(flags.inherited(Column::Visibility, id(3)));
    assert!(!flags.inherited(Column::Visibility, id(2)));
    assert!(!flags.pickable(id(3)) && flags.pickable(id(4)));
    flags.toggle(id(1), Column::Visibility, &rows);
    assert!(!flags.hidden().contains(&id(1)));
    assert!(flags.hidden().contains(&id(2)) && flags.hidden().contains(&id(3)));
    flags.switch_scene(true);
    flags.reset(Column::Picking);
    assert!(flags.pickable(id(1)) && !flags.pickable(id(2)));
    flags.switch_scene(true);
    flags.rebuild(&rows);
    assert!(flags.pickable(id(2)) && flags.hidden().is_empty());
    flags.switch_scene(false);
    flags.rebuild(&rows);
    assert!(!flags.pickable(id(1)) && flags.hidden().contains(&id(3)));
    flags.rebuild(&[(id(1), 0, false), (id(3), 0, false)]);
    assert!(flags.pickable(id(3)) && flags.hidden().is_empty());
    flags.reset(Column::Picking);
    assert!(!flags.needs_sync());
}

#[test]
fn camera_history_and_bookmarks_never_restore_an_unapplied_focus() {
    let (_scratch, mut app) = showcase();
    let size = [800, 580];
    let home = app.orbit.view(size);
    app.state.select(Some(EntityId::from_raw(22)));
    app.orbit.focus_selection(&app.state);
    app.orbit = app.orbit.bookmark();
    apply_focus(&mut app, size);
    assert_eq!(app.orbit.view(size), home);
    app.orbit.focus_selection(&app.state);
    apply_focus(&mut app, size);
    assert!(app.orbit.has_previous());
    app.orbit.revisit(false);
    assert_eq!(app.orbit.view(size), home);
    assert!(app.orbit.has_next());
    app.orbit.zoom(120., 1.);
    assert!(!app.orbit.has_next());
    assert_ne!(app.orbit.view(size), home);
}

#[test]
fn compass_only_hits_visible_axes_and_grid_follows_the_snap_plane() {
    let mut orbit = Orbit::from_world(EditorState::demo().world());
    let screen = [800., 450.];
    assert!(orbit.compass([0.; 2], [159., 450.]).is_none());
    let compass = orbit.compass([120., 40.], screen).unwrap();
    assert_eq!(compass.center, [174., 436.]);
    assert!(compass.contains(compass.center));
    assert_eq!(compass.target(compass.center), None);
    assert_eq!(compass.axes().count(), 2);
    for (axis, vec) in compass.axes() {
        for sign in [1., -1.] {
            let p = std::array::from_fn(|i| compass.center[i] + sign * vec[i]);
            assert!(compass.contains(p));
            assert_eq!(compass.target(p), Some((axis, sign)));
        }
    }
    let view = orbit.view([800, 450]).0;
    orbit.grid_lines(screen, view, 0.5, |_, _, _, _| panic!("默认网格应关闭"));
    orbit.grid.visible = true;
    orbit.grid.normal = Some(2);
    let mut axes = Vec::new();
    orbit.grid_lines(screen, view, 0.5, |axis, index, a, b| {
        assert_ne!(axis, 2);
        assert_ne!(a, b);
        if index == 0. {
            axes.push(axis);
        }
    });
    assert_eq!(axes, [0, 1]);
    orbit.grid_lines(screen, view, 0., |_, _, _, _| panic!("无效步长不绘制"));
}
