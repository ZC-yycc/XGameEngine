use super::*;
use crate::{
    assets_ops::browser::Browser,
    prefab_ops::placement::Surface,
    scene_view::{flags::SceneFlags, picking::SceneRay, Orbit},
    workspace_input::Drag,
};
use xgc_render::{MeshCache, Renderer};

#[test]
fn placement_session_repeated_release_creates_only_one_tree() {
    let (dir, mut state) = project();
    let start = state.world().len();
    let action = precise(&mut state);
    action.commit(&mut state).unwrap();
    let files = snapshot(&dir.0);
    let world = state.world().world_data();
    assert!(
        action.commit(&mut state).is_err(),
        "A repeated release created a second tree"
    );
    assert_eq!(state.world().world_data(), world);
    assert!(snapshot(&dir.0) == files);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().len(), start);
    assert!(!state.can_undo());
}

#[test]
fn placement_session_play_and_stop_retire_the_preview() {
    let (dir, mut state) = project();
    let action = precise(&mut state);
    state.play(Default::default()).unwrap();
    state.stop();
    let files = snapshot(&dir.0);
    let world = state.world().world_data();
    assert!(
        action.commit(&mut state).is_err(),
        "A release survived a Play session"
    );
    assert_eq!(state.world().world_data(), world);
    assert!(snapshot(&dir.0) == files);
    assert!(!state.can_undo());
}

#[test]
fn placement_session_new_preview_retires_old_confirmation() {
    let (dir, mut state) = project();
    let old = precise(&mut state);
    let latest = precise(&mut state);
    let files = snapshot(&dir.0);
    assert!(
        old.commit(&mut state).is_err(),
        "An old release overtook a fresh preview"
    );
    assert!(snapshot(&dir.0) == files);
    assert!(!state.can_undo());
    latest.commit(&mut state).unwrap();
}

#[test]
fn placement_session_coordinates_survive_cancel_but_not_scene_switches() {
    use crate::scene_ops::draft::{Choice, Destination, Review};
    let (dir, mut state) = project();
    let files = snapshot(&dir.0);
    let action = precise(&mut state);
    let xyz = ["1.125", "-0.125", "NaN"].map(str::to_owned);
    action.edit_coordinates(&mut state, xyz.clone()).unwrap();
    assert!(action.commit(&mut state).unwrap_err().contains("finite"));
    action.cancel(&mut state).unwrap();
    assert_eq!(state.placement().path(), ASSET);
    assert_eq!(state.placement().coordinates(), &xyz);
    assert!(state.placement().preview().is_none());
    let next = state.preview_placement(Mode::Exact, None).unwrap();
    assert!(action.cancel(&mut state).is_err());
    assert!(action
        .edit_coordinates(&mut state, Default::default())
        .is_err());
    assert!(action.commit(&mut state).is_err());
    next.edit_coordinates(&mut state, ["1.125", "-0.125", "3.5"].map(str::to_owned))
        .unwrap();
    state.edit_placement_path("missing.prefab.json".into());
    assert!(next.commit(&mut state).is_err());
    assert!(state.preview_placement(Mode::Exact, None).is_err());
    let next = precise(&mut state);
    let mut close = Review::new(Destination::Close, &mut state);
    close.decide(&mut state, Choice::Cancel).unwrap();
    assert!(next.commit(&mut state).is_err());
    assert_eq!(state.placement().coordinates()[2], "3.5");
    let next = precise(&mut state);
    state.open_scene(OTHER).unwrap();
    state.open_scene(SCENE).unwrap();
    assert!(next.commit(&mut state).is_err());
    assert_eq!(state.placement().path(), "");
    assert_eq!(state.placement().coordinates(), &["0", "0", "0"]);
    assert!(snapshot(&dir.0) == files);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn placement_session_card_and_manual_require_a_fresh_source() {
    for card in [true, false] {
        let (dir, mut state) = project();
        let browser = Browser::open(&state).unwrap();
        let hit = browser.hit(browser.position(ASSET).unwrap()).unwrap();
        let path = dir.0.join(ASSET);
        let before = state.world().world_data();
        let old = if card {
            browser
                .preview_placement(&mut state, &hit, Mode::Exact, None)
                .unwrap()
        } else {
            state.edit_placement_path(format!(" {ASSET} "));
            state.preview_placement(Mode::Exact, None).unwrap()
        };
        let xyz = ["1.125", "-0.125", "2.75"].map(str::to_owned);
        old.edit_coordinates(&mut state, xyz.clone()).unwrap();
        let original = fs::read_to_string(&path).unwrap();
        fs::write(&path, original.replace("Middle", "中段")).unwrap();
        let files = snapshot(&dir.0);
        assert_eq!(
            old.commit(&mut state).unwrap_err(),
            "Prefab changed. Start placement again."
        );
        assert!(old.commit(&mut state).is_err());
        assert!(state.placement().preview().is_none());
        assert_eq!(state.placement().coordinates(), &xyz);
        assert_eq!(state.world().world_data(), before);
        assert!(snapshot(&dir.0) == files);
        assert!(!state.can_undo());
        let fresh = state.preview_placement(Mode::Exact, None).unwrap();
        let id = fresh.commit(&mut state).unwrap();
        assert_eq!(state.selected(), Some(id));
        assert_eq!(state.entity_position(id), Some([1.125, -0.125, 2.75]));
        assert_eq!(state.world().len(), before.entities.len() + 3);
        assert!(state.entities().iter().any(|e| e.name == "中段"));
    }
}

#[test]
fn placement_session_rejects_stale_or_foreign_cards_before_replacing_the_draft() {
    let (dir, mut state) = project();
    let mut browser = Browser::open(&state).unwrap();
    let old = browser.hit(browser.position(ASSET).unwrap()).unwrap();
    browser.refresh(&state).unwrap();
    let files = snapshot(&dir.0);
    let active = precise(&mut state);
    assert!(browser
        .preview_placement(&mut state, &old, Mode::Exact, None)
        .is_err());
    assert!(active.view(&state).is_ok());
    let mut other = EditorState::open(&dir.0).unwrap();
    let hit = browser.hit(browser.position(ASSET).unwrap()).unwrap();
    assert!(browser
        .preview_placement(&mut other, &hit, Mode::Exact, None)
        .is_err());
    assert!(other.placement().preview().is_none());
    assert!(snapshot(&dir.0) == files);
}

#[test]
fn placement_session_rejects_a_missing_root_transform_before_allocating() {
    let (dir, mut state) = project();
    let old = precise(&mut state);
    let mut prefab = xgc_world::World::new();
    prefab.spawn((Name {
        value: "Empty root".into(),
    },));
    xgc_store::save_prefab(
        &dir.0.join(ASSET),
        &xgc_store::PrefabDefinition::Flat {
            world: prefab.world_data(),
        },
    )
    .unwrap();
    let before = state.world().world_data();
    let files = snapshot(&dir.0);
    assert!(state.preview_placement(Mode::Exact, None).is_err());
    assert!(old.commit(&mut state).is_err());
    assert!(state.placement().preview().is_none());
    assert!(snapshot(&dir.0) == files);
    assert_eq!(state.world().world_data(), before);
    assert_eq!(state.selected(), Some(ROOT));
    assert!(!state.is_dirty() && !state.can_undo() && !state.can_redo());
}

#[test]
fn placement_session_escape_right_drag_outside_and_lost_capture_never_allocate() {
    use crate::workspace_input::ButtonChange::{Other, PrimaryUp};
    let (dir, mut state) = project();
    state.open_scene(OTHER).unwrap();
    let path = dir.0.join(ASSET);
    let original = fs::read_to_string(&path).unwrap();
    let cubes = original.replace("guid://43b41a2008432f77ca7fbca93854f890", "builtin://cube");
    fs::write(&path, &cubes).unwrap();
    let mut renderer = Renderer::new(MeshCache::with_assets(state.asset_paths()));
    let orbit = Orbit::from_world(state.world());
    let point = [300., 230.];
    let ray_at = |p| SceneRay::new(&orbit, [800, 450], [100., 100.], [400., 225.], p);
    let browser = Browser::open(&state).unwrap();
    let hit = browser.hit(browser.position(ASSET).unwrap()).unwrap();
    let before = state.world().world_data();
    let files = snapshot(&dir.0);
    let mut surface = Surface {
        renderer: &mut renderer,
        flags: &SceneFlags::default(),
        grid: None,
    };
    for event in [
        Drag::resolve(true, true, [].into_iter()),
        Drag::resolve(false, false, [Other].into_iter()),
        Drag::resolve(false, false, [PrimaryUp(point), Other].into_iter()),
        Drag::resolve(false, false, [].into_iter()),
        Drag::resolve(false, false, [PrimaryUp([99., 230.])].into_iter()),
    ] {
        let active = browser
            .preview_placement(&mut state, &hit, Mode::Drag, Some(surface.renderer))
            .unwrap();
        assert!(active.commit(&mut state).is_err());
        let ground = active
            .target(&state, &ray_at(point).unwrap(), &mut surface)
            .unwrap()
            .unwrap();
        assert!(ground.entity.is_none());
        assert_eq!(ground.contact[1], 0.);
        assert!(active
            .drag(&mut state, Drag::Held, &mut surface, ray_at)
            .unwrap()
            .is_none());
        assert!(active
            .drag(&mut state, event, &mut surface, ray_at)
            .unwrap()
            .is_none());
        assert!(state.placement().preview().is_none());
        assert!(active
            .drag(&mut state, Drag::Release(point), &mut surface, ray_at)
            .is_err());
        assert!(snapshot(&dir.0) == files);
        assert_eq!(state.world().world_data(), before);
        assert!(!state.can_undo());
    }
    let active = browser
        .preview_placement(&mut state, &hit, Mode::Click, Some(surface.renderer))
        .unwrap();
    active.press_primary(&mut state, None).unwrap();
    assert!(active
        .drag(&mut state, Drag::Release(point), &mut surface, ray_at)
        .unwrap()
        .is_none());
    active
        .press_primary(&mut state, ray_at(point).as_ref())
        .unwrap();
    fs::write(&path, cubes.replace("Middle", "Changed")).unwrap();
    let files = snapshot(&dir.0);
    assert_eq!(
        active
            .drag(&mut state, Drag::Release(point), &mut surface, ray_at)
            .unwrap_err(),
        "Prefab changed. Start placement again."
    );
    assert!(state.placement().preview().is_none());
    assert!(snapshot(&dir.0) == files);
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[cfg(windows)]
#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，分别在两份 XGame 副本核对场景拾取和保存结果"]
fn placement_session_xgame_click_and_drag_pick_the_release_surface() {
    use crate::play::native_tests::{assert_project_unchanged, env_path, project_files};
    use crate::scene_view::flags::Column;
    use crate::scratch::Scratch;
    let project = env_path("XGC_SAVE_PROJECT");
    let input = project_files(&project);
    for mode in [Mode::Click, Mode::Drag] {
        let folder = Scratch::new();
        let copy = folder.0.join("放置");
        let mut state = EditorState::load(&project, false).unwrap();
        state.save_project_as(&copy).unwrap();
        let files = project_files(&copy);
        let before = state.world().world_data();
        let mut renderer = Renderer::new(MeshCache::with_assets(state.asset_paths()));
        let mut rows = Vec::new();
        crate::hierarchy::rebuild(&mut rows, state.world());
        let mut flags = SceneFlags::default();
        let orbit = Orbit::from_world(state.world());
        let browser = Browser::open(&state).unwrap();
        let card = browser.hit(browser.position(ASSET).unwrap()).unwrap();
        let action = browser
            .preview_placement(&mut state, &card, mode, Some(&mut renderer))
            .unwrap();
        let preview = action.view(&state).unwrap();
        assert_eq!(preview.mode(), mode);
        assert!(!preview.geometry.faces.is_empty() && !preview.geometry.dense);
        let bounds = preview.geometry.bounds.unwrap();
        assert!((bounds.min[1] + 0.5).abs() < 0.001);
        assert!((bounds.max[1] - 2.7).abs() < 0.001);
        let origin = [137., 51.];
        let extent = [800., 450.];
        let spinner = EntityId::from_raw(16);
        let ground = EntityId::from_raw(12);
        let release = |size| {
            let p = crate::gizmo::project(orbit.view(size).0, [0., 1., 0.], extent).unwrap();
            [origin[0] + p[0], origin[1] + p[1]]
        };
        let grid = Some(0.25);
        for size in [[1280, 720], [1440, 810], [1920, 1080]] {
            let ray = SceneRay::new(&orbit, size, origin, extent, release(size)).unwrap();
            for col in [Column::Picking, Column::Visibility] {
                for entity in [spinner, ground] {
                    let mut surface = Surface {
                        renderer: &mut renderer,
                        flags: &flags,
                        grid,
                    };
                    let target = action.target(&state, &ray, &mut surface).unwrap().unwrap();
                    assert_eq!(target.entity, Some(entity));
                    assert_eq!(target.contact[0] % 0.25, 0.);
                    assert_eq!(target.contact[2] % 0.25, 0.);
                    assert!((target.root[1] + bounds.min[1] - target.contact[1]).abs() < 0.0001);
                    flags.toggle(spinner, col, &rows);
                }
            }
        }
        assert_project_unchanged(&copy, &files);
        assert_eq!(state.world().world_data(), before);
        let size = [1440, 810];
        let point = release(size);
        let ray_at = |p| SceneRay::new(&orbit, size, origin, extent, p);
        let mut surface = Surface {
            renderer: &mut renderer,
            flags: &flags,
            grid,
        };
        let hover = action
            .target(
                &state,
                &ray_at([point[0] + 45., point[1] + 30.]).unwrap(),
                &mut surface,
            )
            .unwrap()
            .unwrap();
        let expected = action
            .target(&state, &ray_at(point).unwrap(), &mut surface)
            .unwrap()
            .unwrap();
        assert_ne!(expected.root, hover.root);
        if mode == Mode::Click {
            action
                .press_primary(&mut state, ray_at(point).as_ref())
                .unwrap();
        }
        let root = action
            .drag(&mut state, Drag::Release(point), &mut surface, ray_at)
            .unwrap()
            .unwrap();
        let placed = state.world().world_data();
        assert_eq!(state.selected(), Some(root));
        assert_eq!(state.entity_position(root), Some(expected.root));
        assert_eq!(placed.entities.len(), before.entities.len() + 3);
        assert_eq!(placed.revision, before.revision + 1);
        assert!(state.prefab_instance(root).unwrap().root);
        let allocated = project_files(&copy);
        assert!(action
            .drag(&mut state, Drag::Release(point), &mut surface, ray_at)
            .is_err());
        assert_project_unchanged(&copy, &allocated);
        assert_eq!(state.world().world_data(), placed);
        assert!(state.undo().unwrap() && !state.can_undo());
        assert_eq!(state.world().world_data().entities, before.entities);
        assert!(state.redo().unwrap());
        assert_eq!(state.world().world_data().entities, placed.entities);
        state.save().unwrap();
        let reopened = EditorState::open(&copy).unwrap();
        assert_eq!(reopened.entity_position(root), Some(expected.root));
        assert_eq!(reopened.world().world_data().entities, placed.entities);
        let saved = project_files(&copy);
        assert_eq!(
            files.keys().collect::<Vec<_>>(),
            saved.keys().collect::<Vec<_>>()
        );
        for (file, entry) in &files {
            if file == Path::new(MANIFEST) || file == Path::new("scenes/showcase.json") {
                assert!(entry.0 != saved[file].0, "预期写入 {file:?}");
            } else {
                assert!(*entry == saved[file], "放置波及 {file:?}");
            }
        }
        assert_project_unchanged(&project, &input);
        eprintln!("{mode:?}   root={root}   {expected:?}   members=3");
    }
}
