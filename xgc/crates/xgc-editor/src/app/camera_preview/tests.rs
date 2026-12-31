use super::*;
use xgc_reflect::{Component, Value};
use xgc_render::GpuContext;
use xgc_world::{GlobalTransform, Material, MeshRenderer, Transform, World};

fn fixture() -> (EditorState, EntityId, EntityId) {
    let mut world = World::new();
    let camera = |x| Transform {
        position: [x, 0., 5.],
        ..Default::default()
    };
    let a = world.spawn((
        Camera::default(),
        camera(0.),
        GlobalTransform::from_local(&camera(0.)),
    ));
    let b = world.spawn((
        Camera {
            active: false,
            ..Default::default()
        },
        camera(1.),
        GlobalTransform::from_local(&camera(1.)),
    ));
    let ids = (world.entity(a).unwrap(), world.entity(b).unwrap());
    // 每种画幅的左右各有一个红色标记，上下边缘在所有画幅中共享位置。
    for (x, y) in [(4.85, 0.), (3.62, 0.), (2.72, 0.), (1.53, 0.), (0., 2.72)] {
        for sign in [-1., 1.] {
            let t = Transform {
                position: [sign * x, sign * y, 0.],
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
    state.select(Some(ids.0));
    (state, ids.0, ids.1)
}

#[test]
fn pinning_or_switching_to_a_disabled_camera_never_activates_it() {
    let (mut state, main, other) = fixture();
    let before = state.world().world_data();
    let mut preview = Preview {
        pinned: Some(other),
        aspect: Aspect::Portrait,
        ..Default::default()
    };
    assert_eq!(preview.target(&state), Some(other));
    let lens = Lens::read(state.world(), other, preview.aspect.size()).unwrap();
    assert_eq!(lens.view.1, [1., 0., 5.]);
    assert_eq!(state.world().active_camera().unwrap().0, main);
    state.play(Default::default()).unwrap();
    assert_eq!(preview.target(&state), None);
    state.stop();
    preview.reset();
    state.select(Some(main));
    assert_eq!(preview.target(&state), Some(main));
    assert_eq!(preview.aspect.size(), DEFAULT_UI_VIEWPORT);
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn invalid_lens_keeps_authored_parameters_and_redo() {
    let (mut state, main, _) = fixture();
    for (field, value) in [("near", -1.), ("far", 0.05), ("fov_y_deg", 180.)] {
        state
            .edit_field(main, Camera::ID.0, field, Value::F64(value))
            .unwrap();
        let before = state.world().world_data();
        assert!(Lens::read(state.world(), main, DEFAULT_UI_VIEWPORT).is_err());
        assert_eq!(before, state.world().world_data());
        state.undo().unwrap();
        assert!(Lens::read(state.world(), main, DEFAULT_UI_VIEWPORT).is_ok());
        assert!(state.can_redo());
    }
}

fn read_preview(app: &EditorApp<'_>) -> Vec<u8> {
    let v = app.viewport.as_ref().unwrap();
    let pic = app.camera_preview.picture.as_ref().unwrap();
    assert!(pic.error.is_none(), "{:?}", pic.error);
    v.context
        .read_texture_rgba8(&pic.texture, pic.size[0], pic.size[1])
        .unwrap()
}

#[test]
#[ignore = "需要 GPU，画面边缘带标记的无 HUD 场景与游戏渲染逐像素对照"]
fn camera_preview_matches_game_edges_at_all_aspects() {
    let (state, main, other) = fixture();
    let mut app = EditorApp::new(state, Default::default());
    let gpu = GpuContext::headless().unwrap();
    let mut painter = egui_wgpu::Renderer::new(
        gpu.device(),
        wgpu::TextureFormat::Rgba8Unorm,
        None,
        1,
        false,
    );
    app.ensure_viewport([720, 400], &mut painter, || gpu);
    let before = app.state.world().world_data();
    for aspect in [
        Aspect::Game,
        Aspect::Classic,
        Aspect::Square,
        Aspect::Portrait,
    ] {
        app.camera_preview.aspect = aspect;
        app.prepare_camera_preview(&mut painter);
        let [w, h] = aspect.size();
        let pixels = read_preview(&app);
        let ctx = &app.viewport.as_ref().unwrap().context;
        let (texture, id) = EditorApp::viewport_texture(ctx, &mut painter, [w, h]);
        let mut game = app.project_renderer(ctx);
        game.render_game(ctx, &texture, app.state.world(), &Default::default())
            .unwrap();
        let actual = ctx.read_texture_rgba8(&texture, w, h).unwrap();
        painter.free_texture(&id);
        let diff = pixels.iter().zip(&actual).filter(|(a, b)| a != b).count();
        assert_eq!(diff, 0, "{w}×{h} 取景与游戏不一致");
        for (x, y) in [(0.03, 0.5), (0.97, 0.5), (0.5, 0.03), (0.5, 0.97)] {
            let i = (((y * h as f32) as u32) * w + (x * w as f32) as u32) as usize * 4;
            assert!(
                pixels[i].saturating_sub(pixels[i + 1]) > 25,
                "{w}×{h} 标记 {x} {y} 缺失 {:?}",
                &pixels[i..i + 4]
            );
        }
    }
    let initial = read_preview(&app);
    app.state.select(Some(other));
    app.prepare_camera_preview(&mut painter);
    assert!(read_preview(&app) != initial);
    assert_eq!(app.state.world().active_camera().unwrap().0, main);
    assert_eq!(app.state.world().world_data(), before);
    app.state.select(Some(main));
    app.state
        .edit_field(main, Camera::ID.0, "fov_y_deg", Value::F64(85.))
        .unwrap();
    app.prepare_camera_preview(&mut painter);
    assert!(read_preview(&app) != initial);
    app.state.undo().unwrap();
    app.prepare_camera_preview(&mut painter);
    assert!(read_preview(&app) == initial && app.state.can_redo());
    app.camera_preview.pinned = Some(main);
    app.state.remove_component(main, Camera::ID.0).unwrap();
    app.prepare_camera_preview(&mut painter);
    assert!(app.camera_preview.picture.is_none() && app.camera_preview.pinned.is_none());
}

#[test]
#[ignore = "GPU 只改灯光不改实体，取景不得继续使用旧画面"]
fn light_check_lighting_invalidates_camera_picture_without_entity_edit() {
    let (state, _, _) = fixture();
    let mut app = EditorApp::new(state, Default::default());
    let gpu = GpuContext::headless().unwrap();
    let mut painter = egui_wgpu::Renderer::new(
        gpu.device(),
        wgpu::TextureFormat::Rgba8Unorm,
        None,
        1,
        false,
    );
    app.ensure_viewport([720, 400], &mut painter, || gpu);
    let before = read_preview(&app);
    let env = app.state.world().environment().clone();
    let rev = app.state.world().revision();
    app.state
        .world
        .set_environment(xgc_world::SceneEnvironment {
            ambient: [0.; 3],
            lights: Vec::new(),
        });
    assert_eq!(app.state.world().revision(), rev);
    app.prepare_camera_preview(&mut painter);
    assert!(before != read_preview(&app), "灯光已全关，相机仍在复用旧帧");
    app.state.world.set_environment(env);
    app.prepare_camera_preview(&mut painter);
    assert!(before == read_preview(&app));
}
