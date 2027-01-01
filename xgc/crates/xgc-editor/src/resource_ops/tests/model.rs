//! 仅对真实选择器发出操作。时间由测试驱动，采样不推进试玩或场景时钟。
use super::*;
use crate::resource_ops::selection::model::{Handle, View};
use std::time::Duration;
use xgc_render::{Bounds, MeshCache, Renderer};
use xgc_world::{GlobalTransform, MeshRenderer};

const FOX: &str = "Resources/Fox.gltf";
const BOX: &str = "Resources/Box.glb";
const SIZE: [f32; 3] = [25.19, 79.03, 154.72];

fn preview(state: &EditorState) -> Handle {
    state.resource_selection().unwrap().model_preview().unwrap()
}

fn clip(view: &View<'_>, name: &str) -> usize {
    view.clips().iter().position(|c| c.name == name).unwrap()
}

fn size(bounds: Bounds) -> [f32; 3] {
    std::array::from_fn(|i| bounds.max[i] - bounds.min[i])
}

fn near(actual: [f32; 3], expected: [f32; 3]) {
    for i in 0..3 {
        assert!(
            (actual[i] - expected[i]).abs() < 0.005,
            "{actual:?} 与 {expected:?}"
        );
    }
}

fn fox() -> (Scratch, EditorState, Picker, Library) {
    let tmp = model_project();
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, Binding::Model, FOX);
    (tmp, state, picker, library)
}

#[test]
fn model_clips_list_clock_and_reset_without_editing() {
    let (_tmp, mut state, picker, library) = fox();
    let before = state.world().world_data();
    let handle = preview(&state);
    {
        let mut view = handle.view(&mut state).unwrap();
        assert_eq!(
            view.clips()
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["Survey", "Walk", "Run"]
        );
        assert_eq!(view.selected(), None);
        assert!(view.play(Duration::ZERO).is_err());
        let rest = view.frame();
        assert_eq!(rest.entity, Some(SPINNER));
        near(size(rest.local), SIZE);
        near(size(rest.transformed.unwrap()), SIZE);
        let walk = clip(&view, "Walk");
        assert_eq!(format!("{:.2}", view.clips()[walk].duration), "0.71");
        view.choose(Some(walk)).unwrap();
        view.play(Duration::from_secs(4)).unwrap();
        assert!(view.tick(Duration::from_millis(4200)));
        assert_eq!(view.time(), 0.2);
        assert!(view.playing());
    }
    picker.hide(&mut state).unwrap();
    let picker = state.resource_selection().unwrap().picker();
    assert!(handle.view(&mut state).is_err());
    let reopened = preview(&state);
    {
        let mut view = reopened.view(&mut state).unwrap();
        assert!(!view.playing() && !view.tick(Duration::from_secs(98)));
        assert_eq!(view.time(), 0.2);
        assert_eq!(view.selected(), Some(clip(&view, "Walk")));
        let run = clip(&view, "Run");
        assert_eq!(format!("{:.2}", view.clips()[run].duration), "1.16");
        view.choose(Some(run)).unwrap();
        assert_eq!(view.time(), 0.);
        assert!(!view.playing());
    }
    picker.choose(&mut state, &library, BOX).unwrap();
    assert!(reopened.view(&mut state).is_err());
    let mut view = preview(&state).view(&mut state).unwrap();
    assert!(view.clips().is_empty() && view.selected().is_none());
    assert!(view.choose(Some(0)).is_err());
    assert!(view.play(Duration::ZERO).is_err());
    picker.cancel(&mut state).unwrap();
    assert_eq!(before, state.world().world_data());
    assert!(!state.is_dirty() && !state.can_undo() && !state.is_playing());
}

#[test]
fn model_clips_scrub_and_pick_after_applying_only_the_mesh() {
    let (_tmp, mut state, picker, library) = fox();
    let before = state.world().world_data();
    let handle = preview(&state);
    let mut view = handle.view(&mut state).unwrap();
    let rest = view.frame().image.clone();
    let run = clip(&view, "Run");
    let end = view.clips()[run].duration;
    view.choose(Some(run)).unwrap();
    view.play(Duration::ZERO).unwrap();
    view.scrub(0.21).unwrap();
    assert!(!view.playing());
    assert!(!view.tick(Duration::from_secs(1)));
    assert!(view.frame().image != rest);
    view.scrub(end + 1.).unwrap();
    assert_eq!(view.time(), end);
    assert!(!view.frame().clip_unavailable);
    view.choose(None).unwrap();
    assert_eq!(view.time(), 0.);
    assert!(view.frame().image == rest);
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo() && !state.is_playing());
    picker.apply(&mut state, &library).unwrap();
    assert!(handle.view(&mut state).is_err());
    assert_eq!(
        Binding::Model.current(&state, SPINNER),
        Some(library.reference(FOX).unwrap())
    );
    let mut renderer = Renderer::new(MeshCache::with_assets(state.asset_paths()));
    let actual = renderer
        .selection_bounds(state.world(), &[SPINNER])
        .unwrap()
        .unwrap();
    near(size(actual), SIZE);
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(
        Binding::Model.current(&state, SPINNER),
        Some("builtin://cube")
    );
    assert!(!state.is_dirty());
}

#[test]
fn model_clips_stay_on_the_last_key_until_playback_advances() {
    let (_tmp, mut state, _picker, _library) = fox();
    let mut view = preview(&state).view(&mut state).unwrap();
    let survey = clip(&view, "Survey");
    let length = view.clips()[survey].duration;
    view.choose(Some(survey)).unwrap();
    view.scrub(length).unwrap();
    let captured = view.frame().image.clone();
    let end = view
        .mesh()
        .preview_positions(Some(("Survey", length)))
        .unwrap();
    let expected = crate::assets_ops::geometry::bounds(view.mesh(), &end);
    assert_eq!(view.frame().local, expected);
    let start = Duration::from_secs(10);
    view.play(start).unwrap();
    assert!(!view.tick(start) && !view.tick(Duration::ZERO));
    assert_eq!(view.time(), length);
    assert!(view.frame().image == captured);
    assert!(view.tick(start + Duration::from_millis(200)));
    assert!((view.time() - 0.2).abs() < 1e-6);
    assert!(view.scrub(f32::NAN).is_err() && view.playing());
    assert!(view.choose(Some(usize::MAX)).is_err() && view.playing());
    assert_eq!(view.selected(), Some(survey));
    view.scrub(-1.).unwrap();
    assert_eq!(view.time(), 0.);
    assert!(!view.playing());
}

#[test]
fn model_clips_reject_stale_handles_after_refresh_reselection_and_scene_switch() {
    let (tmp, mut state, picker, library) = fox();
    let old = preview(&state);
    old.view(&mut state).unwrap().choose(Some(0)).unwrap();
    let (_, files) = index(&state);
    picker.refresh(&mut state, &library, &files).unwrap();
    assert!(old.view(&mut state).is_err());
    let fresh = preview(&state);
    assert_eq!(fresh.view(&mut state).unwrap().selected(), None);
    picker.choose(&mut state, &library, FOX).unwrap();
    assert!(fresh.view(&mut state).is_err());
    let current = preview(&state);
    fs::remove_file(tmp.0.join("Resources/Fox.bin")).unwrap();
    assert!(picker.apply(&mut state, &library).is_err());
    assert!(current.view(&mut state).is_ok());
    picker.refresh(&mut state, &library, &files).unwrap();
    assert!(current.view(&mut state).is_err());
    assert!(picker.selection(&state).unwrap().model_preview().is_none());
    picker.choose(&mut state, &library, BOX).unwrap();
    let box_handle = preview(&state);
    state.open_scene("empty.json").unwrap();
    assert!(box_handle.view(&mut state).is_err());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn model_clips_orbit_reuses_the_frame_and_the_ruler_follows_display_size() {
    let (_tmp, mut state, _picker, _library) = fox();
    let before = state.world().world_data();
    let mut view = preview(&state).view(&mut state).unwrap();
    let original = view.frame().image.clone();
    let addr = view.frame().image.rgba.as_ptr();
    assert!(!view.tick(Duration::from_secs(6)));
    assert!(view.orbit([f32::INFINITY, 0.]).is_err());
    assert_eq!(addr, view.frame().image.rgba.as_ptr());
    let (m, pixels) = view.frame().ruler(168., 56.).unwrap();
    let (m2, full) = view.frame().ruler(336., 112.).unwrap();
    assert!(pixels > 0. && pixels <= 56.);
    assert_eq!(m, m2);
    assert_eq!(pixels * 2., full);
    assert!(view.frame().ruler(0., 50.).is_none());
    assert!(view.frame().ruler(160., f32::NAN).is_none());
    view.orbit([85., 23.]).unwrap();
    assert!(view.frame().image != original);
    near(size(view.frame().local), SIZE);
    assert_eq!(before, state.world().world_data());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn model_clips_recompute_world_dimensions_without_moving_the_mesh_to_the_world_origin() {
    let (_tmp, mut state, _picker, _library) = fox();
    let handle = preview(&state);
    let initial = handle.view(&mut state).unwrap().frame().image.clone();
    let key = state.world().key(SPINNER).unwrap();
    let pose = GlobalTransform {
        position: [1.0e8, 2.0e8, 3.0e8],
        scale: [0.02, 0.01, 0.03],
        rotation: [
            0.,
            0.,
            std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        ],
    };
    *state
        .world_mut()
        .unwrap()
        .get_mut::<GlobalTransform>(key)
        .unwrap() = pose;
    let mut view = handle.view(&mut state).unwrap();
    let frame = view.frame();
    near(size(frame.local), SIZE);
    near(
        size(frame.transformed.unwrap()),
        [SIZE[1] * 0.01, SIZE[0] * 0.02, SIZE[2] * 0.03],
    );
    assert!(frame.image != initial);
    assert_eq!(*state.world().get::<GlobalTransform>(key).unwrap(), pose);
}

#[test]
fn model_clips_match_the_pick_triangles_at_start_middle_and_end() {
    use xgc_world::{Animator, World};
    let (_tmp, mut state, _picker, library) = fox();
    let reference = library.reference(FOX).unwrap().to_owned();
    let mut renderer = Renderer::new(MeshCache::with_assets(state.asset_paths()));
    let mut world = World::new();
    let mut view = preview(&state).view(&mut state).unwrap();
    for name in ["Survey", "Walk", "Run"] {
        let index = clip(&view, name);
        view.choose(Some(index)).unwrap();
        for time in [0., 0.21, view.clips()[index].duration] {
            view.scrub(time).unwrap();
            let k = world.spawn((
                GlobalTransform::default(),
                MeshRenderer {
                    model: reference.clone(),
                },
                Animator {
                    clip: name.into(),
                    time,
                    looping: false,
                    ..Default::default()
                },
            ));
            let id = world.entity(k).unwrap();
            let mut triangles = Vec::new();
            renderer
                .visit_selection_triangles(&world, &[id], None, |t| triangles.extend(t))
                .unwrap();
            assert_eq!(triangles.len(), 1728);
            let mesh = view.mesh();
            let expected = crate::assets_ops::geometry::bounds(mesh, &triangles);
            let projected =
                crate::assets_ops::geometry::project::<336, 216>(mesh, &triangles, -0.57, 0.32).0;
            let frame = view.frame();
            assert!(!frame.clip_unavailable);
            near(frame.local.min, expected.min);
            near(frame.local.max, expected.max);
            assert!(frame.image == projected, "{name} {time}");
            assert!(world.despawn(k));
        }
    }
    assert!(!state.is_dirty() && !state.can_undo() && !state.is_playing());
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，只读 XGame 中的 #25"]
fn model_clips_xgame_scale_and_playback() {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let mut state = EditorState::load(&root, false).unwrap();
    let id = EntityId::from_raw(25);
    state.select(Some(id));
    let before = state.world().world_data();
    let (picker, library) = select(&mut state, Binding::Model, FOX);
    assert_eq!(
        Binding::Model.current(&state, id),
        Some(library.reference(FOX).unwrap())
    );
    let mut view = preview(&state).view(&mut state).unwrap();
    let rest = view.frame();
    let local = size(rest.local);
    let scaled = size(rest.transformed.unwrap());
    near(local, SIZE);
    near(scaled, [0.25, 0.79, 1.55]);
    eprintln!("Fox #25 local {local:?} target {scaled:?}");
    for name in ["Walk", "Survey", "Run"] {
        view.choose(Some(clip(&view, name))).unwrap();
        view.play(Duration::ZERO).unwrap();
        for step in 1..=4 {
            assert!(view.tick(Duration::from_millis(step * 50)));
            let frame = view.frame();
            assert!(!frame.clip_unavailable);
            let target = size(frame.transformed.unwrap());
            near(target, size(frame.local).map(|v| v * 0.01));
            assert!(frame.image.rgba.iter().any(|p| p[3] > 0));
        }
        let animated = size(view.frame().transformed.unwrap());
        assert_ne!(animated, scaled);
        eprintln!("{name} time {} target {animated:?}", view.time());
        view.pause();
    }
    picker.cancel(&mut state).unwrap();
    assert!(!state.is_playing() && !state.is_dirty() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn model_clips_reject_ambiguous_names_without_interrupting_the_selected_clip() {
    let tmp = model_project();
    let path = tmp.0.join(FOX);
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replace("Survey", "Run")).unwrap();
    let mut state = open(&tmp, SPINNER);
    let (_picker, _library) = select(&mut state, Binding::Model, FOX);
    let mut view = preview(&state).view(&mut state).unwrap();
    let walk = clip(&view, "Walk");
    view.choose(Some(walk)).unwrap();
    view.play(Duration::ZERO).unwrap();
    assert!(view.tick(Duration::from_millis(85)));
    let duplicates: Vec<_> = view
        .clips()
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (c.name == "Run").then_some(i))
        .collect();
    assert_eq!(duplicates.len(), 2);
    for index in duplicates {
        assert!(view.playable(index).is_err());
        assert!(view.choose(Some(index)).is_err());
        assert_eq!(view.selected(), Some(walk));
        assert_eq!(view.time(), 0.085);
        assert!(view.playing());
    }
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn model_clips_hidden_creation_keeps_the_name_but_never_installs_an_animator() {
    let tmp = model_project();
    let mut state = open(&tmp, SPINNER);
    let before = state.world().world_data();
    let (library, _) = index(&state);
    let picker = Picker::model(&mut state, &library, Some(FOX)).unwrap();
    picker.edit_name(&mut state, "森林 Fox").unwrap();
    let old = preview(&state);
    let mut view = old.view(&mut state).unwrap();
    assert_eq!(view.frame().entity, None);
    let run = clip(&view, "Run");
    view.choose(Some(run)).unwrap();
    view.play(Duration::ZERO).unwrap();
    assert!(view.tick(Duration::from_millis(125)));
    picker.hide(&mut state).unwrap();
    let picker = state.resource_selection().unwrap().picker();
    assert!(old.view(&mut state).is_err());
    assert!(picker.close(&mut state).is_err());
    assert_eq!(state.world().world_data(), before);
    let restored = state.resource_selection().unwrap();
    assert_eq!(restored.model_input(), Some(("森林 Fox", "Fox")));
    let handle = restored.model_preview().unwrap();
    let mut view = handle.view(&mut state).unwrap();
    assert_eq!(view.selected(), Some(run));
    assert!(!view.tick(Duration::from_secs(5)));
    assert_eq!(view.time(), 0.125);
    let Change::Created(id) = picker.apply(&mut state, &library).unwrap() else {
        panic!("应创建模型对象")
    };
    let world = state.world();
    let key = world.key(id).unwrap();
    assert_eq!(world.get::<Name>(key).unwrap().value, "森林 Fox");
    assert_eq!(
        world.get::<MeshRenderer>(key).unwrap().model,
        library.reference(FOX).unwrap()
    );
    assert!(!world.has::<xgc_world::Animator>(key));
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn model_clips_missing_world_transform_is_repaired_by_one_inspector_edit() {
    use crate::properties::components::Target as Inspected;
    use xgc_world::Transform;
    let tmp = model_project();
    let path = tmp.0.join("showcase.json");
    let mut data = xgc_store::load_world(&path).unwrap();
    data.entities[0]
        .components
        .retain(|c| c.component != GlobalTransform::ID);
    xgc_store::save_world(&path, &data).unwrap();
    let mut state = open(&tmp, SPINNER);
    let global = |s: &EditorState| {
        s.world()
            .get::<GlobalTransform>(s.world().key(SPINNER).unwrap())
            .copied()
    };
    let expected = GlobalTransform::from_local(
        state
            .world()
            .get::<Transform>(state.world().key(SPINNER).unwrap())
            .unwrap(),
    );
    assert_ne!(expected.position, [0.; 3]);
    let (picker, _) = select(&mut state, Binding::Model, FOX);
    let handle = preview(&state);
    let mut view = handle.view(&mut state).unwrap();
    let frame = view.frame();
    assert_eq!(frame.entity, Some(SPINNER));
    assert!(frame.transformed.is_none());
    near(size(frame.local), SIZE);
    assert!(global(&state).is_none() && !state.is_dirty());
    Inspected::capture(&state, SPINNER)
        .add(&mut state, GlobalTransform::NAME)
        .unwrap();
    assert_eq!(global(&state), Some(expected));
    near(
        size(
            handle
                .view(&mut state)
                .unwrap()
                .frame()
                .transformed
                .unwrap(),
        ),
        SIZE,
    );
    assert_eq!(
        Binding::Model.current(&state, SPINNER),
        Some("builtin://cube")
    );
    picker.cancel(&mut state).unwrap();
    assert!(state.undo().unwrap() && !state.can_undo());
    assert!(global(&state).is_none() && !state.is_dirty());
    assert!(state.redo().unwrap());
    assert_eq!(global(&state), Some(expected));
    state.save().unwrap();
    let reopened = EditorState::open(&tmp.0).unwrap();
    assert_eq!(global(&reopened), Some(expected));
    assert_eq!(
        Binding::Model.current(&reopened, SPINNER),
        Some("builtin://cube")
    );
}

#[test]
fn model_clips_morph_only_sampler_distinguishes_defaults_from_both_end_keys() {
    // 单三角形无关节。一个目标只移动右侧顶点，首键、末键和默认权重各不相同。
    let tmp = model_project();
    let path = "Resources/Shape.gltf";
    let values = [
        0.0f32, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., 0., 1., 0., 1.,
    ];
    let bytes: Vec<_> = values.into_iter().flat_map(f32::to_le_bytes).collect();
    let document = serde_json::json!({
        "asset":{"version":"2.0"},
        "buffers":[{"uri":"Shape.bin","byteLength":bytes.len()}],
        "bufferViews":[
            {"buffer":0,"byteOffset":0,"byteLength":36},
            {"buffer":0,"byteOffset":36,"byteLength":36},
            {"buffer":0,"byteOffset":72,"byteLength":8},
            {"buffer":0,"byteOffset":80,"byteLength":8}
        ],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,0,0]},
            {"bufferView":2,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]},
            {"bufferView":3,"componentType":5126,"count":2,"type":"SCALAR"}
        ],
        "nodes":[{"mesh":0}],
        "meshes":[{"weights":[0.25],"primitives":[{"attributes":{"POSITION":0},"targets":[{"POSITION":1}]}]}],
        "animations":[{
            "name":"Stretch",
            "samplers":[{"input":2,"output":3,"interpolation":"LINEAR"}],
            "channels":[{"sampler":0,"target":{"node":0,"path":"weights"}}]
        }]
    });
    fs::write(tmp.0.join("Resources/Shape.bin"), bytes).unwrap();
    fs::write(tmp.0.join(path), document.to_string()).unwrap();
    let mut state = open(&tmp, SPINNER);
    let (picker, _library) = select(&mut state, Binding::Model, path);
    let mut view = preview(&state).view(&mut state).unwrap();
    assert!(view.mesh().skin.is_none());
    assert_eq!(view.clips()[0].name, "Stretch");
    let rest = view.frame().image.clone();
    near(size(view.frame().local), [1.25, 1., 0.]);
    view.choose(Some(0)).unwrap();
    for (time, width) in [(0., 1.), (0.5, 1.5), (1., 2.)] {
        view.scrub(time).unwrap();
        let frame = view.frame();
        assert!(!frame.clip_unavailable && frame.image != rest);
        near(size(frame.local), [width, 1., 0.]);
    }
    view.choose(None).unwrap();
    assert!(view.frame().image == rest);
    picker.cancel(&mut state).unwrap();
    assert!(!tmp.0.join("Resources/Shape.gltf.meta").exists());
    assert!(!state.is_dirty() && !state.can_undo());
}
