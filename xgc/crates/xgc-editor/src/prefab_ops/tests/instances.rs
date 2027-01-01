use super::*;
use crate::assets_ops::browser::Browser;

#[test]
fn instance_session_refresh_invalidates_both_valid_and_broken_sources() {
    let (dir, mut state) = project();
    let mut cache = Instances::default();
    let mut browser = Browser::open(&state).unwrap();
    rename(&mut state, "Draft");
    let draft = state.world().world_data();
    let mut rows = cache.summaries(&state);
    assert!(rows.describe(ROOT).unwrap().children);
    let path = dir.0.join(ASSET);
    let original = fs::read(&path).unwrap();
    fs::write(&path, b"invalid").unwrap();
    let files = snapshot(&dir.0);
    browser.refresh(&state).unwrap();
    let mut rows = cache.summaries(&state);
    let broken = rows.describe(MIDDLE).unwrap();
    assert!(
        broken.error.is_some() && broken.path.is_none(),
        "Refresh reused the stale prefab"
    );
    assert!(snapshot(&dir.0) == files);
    fs::write(&path, original).unwrap();
    let files = snapshot(&dir.0);
    browser.refresh(&state).unwrap();
    let mut rows = cache.summaries(&state);
    let repaired = rows.describe(MIDDLE).unwrap();
    assert_eq!(repaired.path, Some(ASSET));
    assert_eq!(repaired.fields, ["core.name.value"]);
    assert_eq!(state.world().world_data(), draft);
    assert!(snapshot(&dir.0) == files);
    assert!(state.can_undo() && state.is_dirty());
}

#[test]
fn instance_session_apply_recomputes_differences_for_both_roots() {
    let (_dir, mut state) = project();
    let second = state
        .instantiate_prefab_file(Path::new(ASSET), Some([3., 2., 1.]))
        .unwrap();
    state.select(Some(ROOT));
    rename(&mut state, "Updated");
    let mut cache = Instances::default();
    let mut changed = |state: &EditorState| {
        let mut rows = cache.summaries(state);
        [ROOT, second].map(|id| rows.describe(id).unwrap().children)
    };
    assert_eq!(changed(&state), [true, false]);
    state.preview_prefab().unwrap().commit(&mut state).unwrap();
    assert_eq!(
        changed(&state),
        [false, true],
        "Apply kept differences from the old source"
    );
}

#[test]
fn instance_session_typed_edit_invalidates_warm_member_and_root_summaries() {
    let (dir, mut state) = project();
    let files = snapshot(&dir.0);
    let mut cache = Instances::default();
    let mut rows = cache.summaries(&state);
    assert!(!rows.describe(ROOT).unwrap().children);
    let world = state.world_mut().unwrap();
    let key = world.key(TOP).unwrap();
    world.get_mut::<Name>(key).unwrap().value = "柱顶".into();
    let mut rows = cache.summaries(&state);
    assert_eq!(rows.describe(TOP).unwrap().fields, ["core.name.value"]);
    assert!(rows.describe(ROOT).unwrap().children);
    assert!(snapshot(&dir.0) == files);
}

fn menu(
    state: &mut EditorState,
    id: EntityId,
) -> crate::scene_ops::views::navigation::InstanceMenu {
    let index = slot(state, id);
    state.instance_menu(index).unwrap()
}

#[test]
fn instance_session_filter_uses_registered_type_and_restores_selection() {
    use xgc_reflect::{ComponentId, F32Component};
    use xgc_world::{ComponentData, PrefabInstance, World};
    let (_dir, fixture) = project();
    let mut data = fixture.world().world_data();
    let normal = EntityId::from_raw(13);
    let plugin = ComponentId(0x8f00_0121);
    let mut registry = xgc_world::builtin_registry();
    registry
        .register_f32(F32Component {
            id: plugin,
            name: "fixture.prefab.instance_hint".into(),
            summary: "同名片段测试".into(),
            fields: vec![],
        })
        .unwrap();
    data.entities
        .iter_mut()
        .find(|e| e.id == normal)
        .unwrap()
        .components
        .push(ComponentData {
            component: plugin,
            fields: vec![],
        });
    let mut world = World::with_project_registry(&registry).unwrap();
    world.restore_world_data(&data).unwrap();
    let mut state = EditorState::new(world);
    state.registry = registry;
    state.select(Some(normal));
    let index = slot(&mut state, normal);
    assert!(state.instance_menu(index).is_none());
    let mut cache = Instances::default();
    assert!(cache.summaries(&state).describe(normal).is_none());
    let original = state.world().world_data();
    state.toggle_object_component(PrefabInstance::NAME).unwrap();
    assert!(state.selected().is_none());
    let view = state.scene_view().unwrap();
    assert_eq!(view.outline().matches(), Some(3));
    assert_eq!(
        [0, 1, 2].map(|i| view.row(i).unwrap().id),
        [ROOT, MIDDLE, TOP]
    );
    assert!(view.row(3).is_none());
    state.search_objects("t:instance");
    assert_eq!(state.scene_view().unwrap().outline().matches(), Some(4));
    state.search_objects("");
    assert_eq!(state.selected(), Some(normal));
    assert_eq!(state.world().world_data(), original);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn instance_session_member_menu_selects_only_its_live_root() {
    let (dir, mut state) = project();
    let files = snapshot(&dir.0);
    state.select(Some(EntityId::from_raw(13)));
    state.search_objects("#24");
    let stale = menu(&mut state, TOP);
    state.search_objects("#23");
    state.search_objects("#24");
    assert!(stale.select_root(&mut state).is_err());
    let old = menu(&mut state, TOP);
    let current = menu(&mut state, TOP);
    assert!(old.select_root(&mut state).is_err());
    assert!(state.selected().is_none());
    assert_eq!(current.select_root(&mut state).unwrap(), ROOT);
    assert_eq!(state.selected(), Some(ROOT));
    assert!(state.scene_view().unwrap().object_query().is_empty());
    let old = menu(&mut state, TOP);
    state.play(Default::default()).unwrap();
    assert!(state.instance_menu(0).is_none());
    state.stop();
    assert!(old.select_root(&mut state).is_err());
    assert!(snapshot(&dir.0) == files);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn instance_session_source_returns_before_search_and_rejects_a_moved_file() {
    let (dir, mut state) = project();
    let mut browser = Browser::open(&state).unwrap();
    let mut cache = Instances::default();
    state.search_objects("Top");
    // 两棵树都有 Top，先越过普通对象，再选中带来源的成员。
    assert_eq!(state.preview_object(true), Some(EntityId::from_raw(15)));
    assert_eq!(state.preview_object(true), Some(TOP));
    let show = |state: &mut EditorState, browser: &mut Browser, cache: &mut Instances| {
        let target = menu(state, TOP);
        browser.reveal_prefab(state, cache, target)
    };
    show(&mut state, &mut browser, &mut cache).unwrap();
    assert_eq!(browser.selected().unwrap().path, ASSET);
    assert!(browser.dismiss_source_or_search(&mut state).unwrap());
    assert_eq!(state.scene_view().unwrap().object_query(), "Top");
    assert_eq!(state.selected(), Some(TOP));
    assert!(browser.selected().is_none());
    show(&mut state, &mut browser, &mut cache).unwrap();
    fs::create_dir(dir.0.join("Prefabs/duplicate")).unwrap();
    fs::rename(
        dir.0.join(ASSET),
        dir.0.join("Prefabs/duplicate/Pillar.prefab.json"),
    )
    .unwrap();
    assert!(show(&mut state, &mut browser, &mut cache).is_err());
    assert!(browser.selected().is_none());
    let mut rows = cache.summaries(&state);
    let info = rows.describe(TOP).unwrap();
    assert!(info.path.is_none() && info.error.is_some());
    assert!(browser.dismiss_source_or_search(&mut state).unwrap());
    assert_eq!(state.selected(), Some(ROOT));
    assert!(state.scene_view().unwrap().object_query().is_empty());
    assert!(!browser.dismiss_source_or_search(&mut state).unwrap());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn instance_session_folded_root_marks_projected_fields_and_follows_undo() {
    let (dir, mut state) = project();
    let files = snapshot(&dir.0);
    state.set_entity_position(ROOT, [4., 3., 2.]).unwrap();
    let mut cache = Instances::default();
    let mut marked = |state: &EditorState| {
        let mut rows = cache.summaries(state);
        let root = rows.describe(ROOT).unwrap();
        assert!(root.fields.is_empty() && root.error.is_none());
        root.children
    };
    assert!(!marked(&state));
    state.scene_view().unwrap().fold(ROOT);
    rename(&mut state, "New name");
    assert!(state
        .scene_view()
        .unwrap()
        .outline()
        .index(MIDDLE)
        .is_none());
    assert!(marked(&state));
    assert!(state.undo().unwrap());
    assert!(!marked(&state));
    assert!(state.redo().unwrap());
    assert!(marked(&state));
    assert!(snapshot(&dir.0) == files);
}

#[test]
fn instance_session_conflict_expires_all_views_without_replacing_the_draft() {
    let (dir, mut state) = project();
    rename(&mut state, "Draft");
    let pending = state.preview_prefab().unwrap();
    let draft = state.world().world_data();
    let mut caches = [Instances::default(), Instances::default()];
    for cache in &mut caches {
        assert!(cache.summaries(&state).describe(ROOT).unwrap().children);
    }
    fs::write(dir.0.join(ASSET), b"broken").unwrap();
    let files = snapshot(&dir.0);
    assert!(pending.commit(&mut state).is_err());
    for cache in &mut caches {
        let mut rows = cache.summaries(&state);
        let root = rows.describe(ROOT).unwrap();
        assert!(root.error.is_some() && root.path.is_none() && !root.children);
    }
    assert_eq!(state.world().world_data(), draft);
    assert!(snapshot(&dir.0) == files);
    assert!(state.can_undo() && state.is_dirty());
}

#[test]
fn instance_session_explicit_reads_recheck_changed_source_for_other_views() {
    let mut stale = Vec::new();
    for operation in ["tree", "field", "review", "placement", "locate"] {
        let (dir, mut state) = project();
        let mut cache = Instances::default();
        rename(&mut state, "Draft");
        let mut rows = cache.summaries(&state);
        assert!(rows.describe(ROOT).unwrap().children);
        let file = dir.0.join(ASSET);
        let replaced = fs::read_to_string(&file)
            .unwrap()
            .replace("Middle", "Draft");
        fs::write(&file, replaced).unwrap();
        let before = snapshot(&dir.0);
        match operation {
            "tree" => {
                state.revert_selected_prefab().unwrap();
            }
            "field" => {
                state
                    .revert_prefab_field(MIDDLE, Name::ID.0, "value")
                    .unwrap();
            }
            "review" => {
                state.preview_prefab().unwrap();
            }
            "placement" => {
                precise(&mut state);
            }
            "locate" => {
                Instances::default().resolve_source(&state, TOP).unwrap();
            }
            _ => unreachable!(),
        }
        let mut rows = cache.summaries(&state);
        let root = rows.describe(ROOT).unwrap();
        if root.error.is_some() || root.children {
            stale.push(operation);
        }
        assert!(snapshot(&dir.0) == before);
    }
    assert!(stale.is_empty(), "Stale summary after {stale:?}");
}

#[cfg(windows)]
#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，核对原生工程层级和只读来源"]
fn instance_session_xgame_filters_marks_and_returns_without_moving_the_camera() {
    use crate::play::native_tests::{assert_project_unchanged, env_path, project_files};
    use xgc_world::PrefabInstance;
    let project = env_path("XGC_SAVE_PROJECT");
    let files = project_files(&project);
    let regular = EntityId::from_raw(21);
    for size in [[1280, 720], [1440, 810], [1920, 1080]] {
        let mut state = EditorState::load(&project, false).unwrap();
        let mut browser = Browser::open(&state).unwrap();
        let mut cache = Instances::default();
        let before = state.world().world_data();
        assert_eq!(before.entities.len(), 24);
        state.select(Some(regular));
        let camera = state.scene_view().unwrap().orbit.view(size);
        for query in ["t:prefab.instance", "t:animation.animator t:core.name", ""] {
            state.search_objects(query);
            assert_eq!(state.scene_view().unwrap().orbit.view(size), camera);
        }
        state.toggle_object_component(PrefabInstance::NAME).unwrap();
        assert!(state.selected().is_none());
        let visible = |state: &mut EditorState| {
            let view = state.scene_view().unwrap();
            assert_eq!(view.outline().matches(), Some(3));
            assert!(view.row(3).is_none());
            assert_eq!(view.orbit.view(size), camera);
            [0, 1, 2].map(|index| view.row(index).unwrap().id)
        };
        assert_eq!(visible(&mut state), [ROOT, MIDDLE, TOP]);
        state
            .edit_field(TOP, Name::ID.0, "value", Value::String("柱顶".into()))
            .unwrap();
        for _ in 0..8 {
            let ids = visible(&mut state);
            assert_eq!(ids, [ROOT, MIDDLE, TOP]);
            let mut rows = cache.summaries(&state);
            for id in ids {
                let info = rows.describe(id).unwrap();
                assert_eq!(info.root, Some(ROOT));
                assert_eq!(info.path, Some(ASSET));
                assert!(info.error.is_none());
                assert_eq!(info.children, id == ROOT);
                if id == TOP {
                    assert_eq!(info.fields, ["core.name.value"]);
                } else {
                    assert!(info.fields.is_empty());
                }
            }
        }
        let target = menu(&mut state, TOP);
        browser.reveal_prefab(&state, &mut cache, target).unwrap();
        assert_eq!(browser.count(), 1);
        assert_eq!(browser.selected().unwrap().path, ASSET);
        assert!(state.placement().preview().is_none());
        assert!(browser.dismiss_source_or_search(&mut state).unwrap());
        assert_eq!(visible(&mut state), [ROOT, MIDDLE, TOP]);
        assert!(state.undo().unwrap());
        assert!(!cache.summaries(&state).describe(ROOT).unwrap().children);
        assert!(browser.dismiss_source_or_search(&mut state).unwrap());
        assert_eq!(state.selected(), Some(regular));
        assert_eq!(state.scene_view().unwrap().orbit.view(size), camera);
        assert_eq!(state.world().world_data(), before);
        assert!(!state.can_undo() && !state.is_dirty());
        assert_project_unchanged(&project, &files);
        eprintln!(
            "width={} members=3/24 root=22 field=24 restored=21",
            size[0]
        );
    }
}
