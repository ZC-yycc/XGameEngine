use super::*;
use xgc_reflect::{Component, Value};
use xgc_world::{GlobalTransform, Material, MeshRenderer, Transform};

fn fixture() -> (EditorState, EntityId, EntityId) {
    let mut world = World::new();
    let [a, b] = [0., 1.].map(|x| {
        let t = Transform {
            position: [x, 0., 5.],
            ..Default::default()
        };
        let key = world.spawn((
            Camera {
                active: x == 0.,
                ..Default::default()
            },
            t,
            GlobalTransform::from_local(&t),
        ));
        world.entity(key).unwrap()
    });
    for (x, y) in [(4.85, 0.), (3.62, 0.), (2.72, 0.), (1.53, 0.), (0., 2.72)] {
        for sign in [-1., 1.] {
            let t = Transform {
                position: [x * sign, y * sign, 0.],
                scale: [0.14; 3],
                ..Default::default()
            };
            world.spawn((
                t,
                GlobalTransform::from_local(&t),
                MeshRenderer {
                    model: "builtin://cube".into(),
                },
                Material {
                    base_color: [1., 0., 0., 1.],
                    ..Default::default()
                },
            ));
        }
    }
    let mut state = EditorState::new(world);
    state.select(Some(a));
    (state, a, b)
}

#[test]
fn inactive_camera_follows_selection_without_taking_the_game_view() {
    let (mut state, main, other) = fixture();
    let before = state.world().world_data();
    let mut preview = Preview::default();
    assert_eq!(preview.sync(&state), Some(main));
    preview.pinned = Some(other);
    assert_eq!(preview.sync(&state), Some(other));
    assert_eq!(state.world().active_camera().unwrap().0, main);
    state.play(Default::default()).unwrap();
    assert_eq!(preview.sync(&state), None);
    state.stop();
    assert_eq!(state.selected(), Some(main));
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
    assert_eq!(preview.sync(&state), Some(other));
    state.remove_component(other, Camera::ID.0).unwrap();
    assert_eq!(preview.sync(&state), Some(main));
    assert!(preview.pinned.is_none());
    state.undo().unwrap();
    preview.pinned = Some(other);
    let (new, _, _) = fixture();
    assert_eq!(preview.sync(&new), Some(main));
    assert!(preview.pinned.is_none());
}

#[test]
fn lens_errors_leave_the_draft_and_redo_intact() {
    let (mut state, id, _) = fixture();
    for (name, value, reason) in [
        ("fov_y_deg", 180., "FOV"),
        ("near", -1., "Near plane"),
        ("far", 0.05, "Far plane"),
    ] {
        state
            .edit_field(id, Camera::ID.0, name, Value::F64(value))
            .unwrap();
        let data = state.world().world_data();
        assert!(Lens::read(state.world(), id, ASPECTS[0].1)
            .err()
            .unwrap()
            .contains(reason));
        assert_eq!(state.world().world_data(), data);
        state.undo().unwrap();
        assert!(Lens::read(state.world(), id, ASPECTS[0].1).is_ok() && state.can_redo());
    }
}

#[test]
fn clip_keeps_crossings_and_rejects_the_far_side_of_the_eye() {
    let line = wire::clip([-2., 0., 0.5, 1.], [2., 0., 0.5, 1.]).unwrap();
    assert_eq!(line, [[0., 0.5], [1., 0.5]]);
    let crossing = wire::clip([0., 0., -2., -1.], [0., 0., 0.5, 1.]).unwrap();
    assert_eq!(crossing, [[0.5; 2]; 2]);
    for a in [[0., 0., -1., -1.], [0., 0., 2., 1.], [f32::NAN, 0., 0., 1.]] {
        assert!(wire::clip(a, a).is_none());
    }
}

#[test]
fn inspector_status_reports_the_actual_camera_and_inactive_targets() {
    let (mut state, main, other) = fixture();
    assert_eq!(controls::status(&state, main), "Game camera");
    assert_eq!(controls::status(&state, other), "Inactive");
    state
        .edit_field(other, Camera::ID.0, "active", Value::Bool(true))
        .unwrap();
    assert_eq!(
        controls::status(&state, other),
        format!("Game uses #{main}")
    );
    state
        .edit_field(main, Camera::ID.0, "active", Value::Bool(false))
        .unwrap();
    assert_eq!(controls::status(&state, other), "Game camera");
}

struct Probe {
    gpu: GpuContext,
    painter: Painter,
    preview: Preview,
}
impl Probe {
    fn new() -> Self {
        let gpu = GpuContext::headless().unwrap();
        assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
        let painter = Painter::new(gpu.device());
        Self {
            gpu,
            painter,
            preview: Preview::default(),
        }
    }
    fn draw(&mut self, state: &EditorState) -> Option<Vec<u8>> {
        self.preview.sync(state)?;
        let view = crate::scene_view::Orbit::from_world(state.world())
            .view([720, 400])
            .0;
        let mut scene = Scene::default();
        self.preview.prepare(
            state,
            state.world(),
            &self.gpu,
            &self.painter,
            &mut scene,
            view,
        );
        let picture = self.preview.picture.as_ref()?;
        let [w, h] = self.preview.size();
        Some(
            self.gpu
                .read_texture_rgba8(picture.target.texture(), w, h)
                .unwrap(),
        )
    }
}

#[test]
#[ignore = "需要显卡，取景与游戏逐字节比较四种画幅及四边标记"]
fn camera_preview_matches_game_edges_at_all_aspects() {
    let (mut state, main, other) = fixture();
    let before = state.world().world_data();
    let mut p = Probe::new();
    for (index, (_, size)) in ASPECTS.into_iter().enumerate() {
        p.preview.aspect = index;
        let pixels = p.draw(&state).unwrap();
        let target = Viewport::new(&p.gpu, &p.painter, size).unwrap();
        let mut game = native::viewport_renderer(&state, &p.gpu);
        game.render_game(&p.gpu, target.texture(), state.world(), &Default::default())
            .unwrap();
        let [w, h] = size;
        let actual = p.gpu.read_texture_rgba8(target.texture(), w, h).unwrap();
        let different = pixels.iter().zip(&actual).filter(|(a, b)| a != b).count();
        assert_eq!(different, 0, "{w}x{h}");
        for (x, y) in [(0.03, 0.5), (0.97, 0.5), (0.5, 0.03), (0.5, 0.97)] {
            let i = 4 * ((y * h as f32) as u32 * w + (x * w as f32) as u32) as usize;
            assert!(
                pixels[i].saturating_sub(pixels[i + 1]) > 25,
                "{w}x{h} {x} {y}"
            );
        }
        eprintln!("camera {w}x{h} different={different} edge_markers=4");
    }
    let initial = p.draw(&state).unwrap();
    state.select(Some(other));
    assert!(p.draw(&state).unwrap() != initial);
    assert_eq!(state.world().active_camera().unwrap().0, main);
    assert_eq!(state.world().world_data(), before);
    state.select(Some(main));
    state
        .edit_field(main, Camera::ID.0, "fov_y_deg", Value::F64(85.))
        .unwrap();
    assert!(p.draw(&state).unwrap() != initial);
    state.undo().unwrap();
    assert!(p.draw(&state).unwrap() == initial && state.can_redo());
    p.preview.pinned = Some(main);
    state.remove_component(main, Camera::ID.0).unwrap();
    assert!(p.draw(&state).is_none() && p.preview.pinned.is_none() && p.preview.picture.is_none());
}

#[test]
#[ignore = "需要显卡，切换到无效镜头后不得展示前一台相机"]
fn invalid_camera_clears_pixels_and_recovers_after_undo() {
    let (mut state, _, other) = fixture();
    let mut p = Probe::new();
    let first = p.draw(&state).unwrap();
    state.select(Some(other));
    state
        .edit_field(other, Camera::ID.0, "near", Value::F64(-1.))
        .unwrap();
    assert!(p.draw(&state).is_none() && p.preview.error.as_ref().unwrap().contains("Near plane"));
    state.undo().unwrap();
    assert!(p.draw(&state).unwrap() != first && p.preview.error.is_none() && state.can_redo());
}

#[test]
#[ignore = "需要显卡，在世界修订号相同时改变光照"]
fn lighting_invalidates_camera_picture_without_entity_edit() {
    let (mut state, _, _) = fixture();
    let mut p = Probe::new();
    let lit = p.draw(&state).unwrap();
    let env = state.world().environment().clone();
    let rev = state.world().revision();
    state.world.set_environment(SceneEnvironment {
        ambient: [0.; 3],
        lights: vec![],
    });
    assert_eq!(state.world().revision(), rev);
    assert!(p.draw(&state).unwrap() != lit);
    state.world.set_environment(env);
    assert!(p.draw(&state).unwrap() == lit);
}
