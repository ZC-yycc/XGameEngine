//! 在同一工程的两个关卡间核对视图、世界与离开请求的边界。
use super::{
    draft, static_project, Choice, Destination, EditorState, EntityId, Outcome, Review, Scratch,
};
use crate::{
    fixtures::resources::{material_project, GROUND},
    resource_ops::{Binding, Library, Usage},
    scene_view::flags::Column,
};
use std::{fs, path::Path};

const FIRST: &str = "showcase.json";
const NEXT: &str = "empty.json";
const ID: EntityId = EntityId::from_raw(13);
const OTHER: EntityId = EntityId::from_raw(22);

fn matching_scenes() -> (Scratch, EditorState) {
    let root = static_project();
    fs::copy(root.0.join(FIRST), root.0.join(NEXT)).unwrap();
    let state = EditorState::open(&root.0).unwrap();
    (root, state)
}

#[test]
fn identical_scenes_remember_their_own_selection_and_pin() {
    let (_root, mut state) = matching_scenes();
    state.select(Some(ID));
    state.toggle_inspector_pin();
    state.select(Some(OTHER));
    state.open_scene(NEXT).unwrap();
    assert_eq!((state.selected(), state.inspector_pin()), (None, None));
    state.select(Some(EntityId::from_raw(14)));
    state.open_scene(FIRST).unwrap();
    assert_eq!(
        (state.selected(), state.inspector_pin()),
        (Some(OTHER), Some(ID))
    );
    state.open_scene(NEXT).unwrap();
    assert_eq!(state.selected(), Some(EntityId::from_raw(14)));
    assert_eq!(state.inspector_pin(), None);
}

#[test]
fn cancelled_switch_cannot_consume_a_late_discard_or_save() {
    for late in [Choice::Discard, Choice::Save] {
        let (root, mut state) = draft();
        let bytes = fs::read(root.0.join(FIRST)).unwrap();
        let before = state.world().world_data();
        let mut leave = Review::new(Destination::Scene(NEXT.into(), None), &mut state);
        assert!(matches!(
            leave.decide(&mut state, Choice::Cancel),
            Ok(Outcome::Cancel)
        ));
        assert!(
            leave.decide(&mut state, late).is_err(),
            "取消后的旧操作仍可离开当前场景"
        );
        assert!(!leave.current(&state));
        assert_eq!(state.current_scene(), Some(FIRST));
        assert_eq!(state.world().world_data(), before);
        assert_eq!(state.selected(), Some(OTHER));
        assert!(state.is_dirty() && state.can_undo());
        assert_eq!(fs::read(root.0.join(FIRST)).unwrap(), bytes);
    }
}

#[test]
fn camera_search_pin_and_inherited_flags_are_local_to_each_scene() {
    let (root, mut state) = matching_scenes();
    let before = fs::read(root.0.join(FIRST)).unwrap();
    let child = EntityId::from_raw(14);
    let size = [684, 580];
    state.select(Some(ID));
    state.toggle_inspector_pin();
    let view = state.scene_view().unwrap();
    let start = view.orbit.view(size);
    view.orbit.toggle_projection();
    let camera = view.orbit.view(size);
    assert_ne!(camera, start);
    view.fold(ID);
    view.toggle_flag(ID, Column::Picking);
    view.field_query = "core.name".into();
    state.search_objects("Pillar");
    let hit = state.scene_view().unwrap().outline().next_hit(None, true);
    assert_eq!(hit, Some(OTHER));
    state.select(hit);
    state.open_scene(NEXT).unwrap();
    assert!(state.selected().is_none() && state.inspector_pin().is_none());
    let view = state.scene_view().unwrap();
    assert_eq!(view.orbit.view(size), start);
    assert!(view.object_query().is_empty() && view.field_query.is_empty());
    assert!(view.flags().pickable(child) && !view.outline().collapsed(ID));
    state.select(Some(child));
    state.open_scene(FIRST).unwrap();
    assert_eq!((state.selected(), state.inspector_pin()), (hit, Some(ID)));
    let view = state.scene_view().unwrap();
    assert_eq!(view.orbit.view(size), camera);
    assert_eq!(view.object_query(), "Pillar");
    assert_eq!(view.field_query, "core.name");
    assert_eq!(view.outline().next_hit(None, true), hit);
    assert!(view.flags().inherited(Column::Picking, child));
    state.search_objects("");
    assert_eq!(state.selected(), Some(ID));
    let view = state.scene_view().unwrap();
    assert!(view.outline().collapsed(ID) && view.outline().index(child).is_none());
    assert!(!state.is_dirty() && !state.can_undo());
    assert_eq!(fs::read(root.0.join(FIRST)).unwrap(), before);
}

#[test]
fn clearing_search_after_return_restores_empty_or_group_origin() {
    let (_root, mut state) = matching_scenes();
    for origin in [vec![], vec![ID, EntityId::from_raw(14)]] {
        state.select_many(origin.clone());
        state
            .scene_view()
            .unwrap()
            .toggle_flag(ID, Column::Visibility);
        state.search_objects("#22");
        state.select(Some(OTHER));
        state.open_scene(NEXT).unwrap();
        assert!(state.scene_view().unwrap().flags().hidden().is_empty());
        state.open_scene(FIRST).unwrap();
        assert_eq!(state.selected(), Some(OTHER));
        assert!(state.scene_view().unwrap().flags().hidden().contains(&ID));
        state.search_objects("  ");
        assert_eq!(state.selection(), origin);
        state
            .scene_view()
            .unwrap()
            .toggle_flag(ID, Column::Visibility);
    }
}

#[test]
fn save_remembers_the_written_version_and_external_edits_reset_the_whole_view() {
    let (root, mut state) = draft();
    let group = vec![EntityId::from_raw(14), OTHER];
    state.toggle_inspector_pin();
    state.select_many(group.clone());
    let view = state.scene_view().unwrap();
    view.orbit.toggle_projection();
    view.toggle_flag(ID, Column::Picking);
    view.field_query = "core.name".into();
    let mut leave = Review::new(Destination::Scene(NEXT.into(), None), &mut state);
    leave.decide(&mut state, Choice::Save).unwrap();
    assert!(!leave.current(&state));
    state.open_scene(FIRST).unwrap();
    assert!(!state.scene_view_changed_on_disk());
    assert_eq!(state.selection(), group);
    assert_eq!(state.inspector_pin(), Some(OTHER));
    assert!(!state.is_dirty() && !state.can_undo() && !state.can_redo());
    assert_eq!(
        state.scene_view().unwrap().orbit.projection(),
        "Orthographic"
    );
    state.search_objects("#22");
    state.open_scene(NEXT).unwrap();
    let mut disk = EditorState::open(&root.0).unwrap();
    disk.checkpoint();
    disk.set_entity_position(OTHER, [17., 0.5, 0.]).unwrap();
    disk.save().unwrap();
    let bytes = fs::read(root.0.join(FIRST)).unwrap();
    state.open_scene(FIRST).unwrap();
    assert!(state.scene_view_changed_on_disk());
    assert!(state.selection().is_empty() && state.inspector_pin().is_none());
    let view = state.scene_view().unwrap();
    assert_eq!(view.orbit.projection(), "Perspective");
    assert!(view.flags().pickable(ID));
    assert!(view.object_query().is_empty() && view.field_query.is_empty());
    assert_eq!(state.world().world_data(), disk.world().world_data());
    assert_eq!(fs::read(root.0.join(FIRST)).unwrap(), bytes);
    state.open_scene(NEXT).unwrap();
    assert!(!state.scene_view_changed_on_disk());
}

#[test]
fn failed_target_keeps_view_for_retry_and_discard_forgets_it() {
    let (root, mut state) = draft();
    let path = root.0.join(NEXT);
    let bytes = fs::read(&path).unwrap();
    let original = fs::read(root.0.join(FIRST)).unwrap();
    state.scene_view().unwrap().orbit.toggle_projection();
    let mut leave = Review::new(Destination::Scene(NEXT.into(), None), &mut state);
    fs::write(&path, b"broken").unwrap();
    for choice in [Choice::Save, Choice::Discard] {
        assert!(leave.decide(&mut state, choice).is_err());
        assert!(leave.current(&state));
        assert_eq!(state.selected(), Some(OTHER));
        assert_eq!(
            state.scene_view().unwrap().orbit.projection(),
            "Orthographic"
        );
    }
    fs::write(path, bytes).unwrap();
    leave.decide(&mut state, Choice::Discard).unwrap();
    state.open_scene(FIRST).unwrap();
    assert_eq!(
        state.scene_view().unwrap().orbit.projection(),
        "Perspective"
    );
    assert!(state.selected().is_none() && !state.is_dirty() && !state.can_undo());
    assert_eq!(fs::read(root.0.join(FIRST)).unwrap(), original);
}

fn material_row(state: &EditorState) -> Usage {
    let files = state.browser_assets().files;
    let project = state.project.as_ref().unwrap();
    let library = Library::collect(project.root(), &files, &project.manifest().search_paths);
    let refs = state.resource_references(Binding::Material, &library, &files);
    refs.rows(Some("Resources/Concrete.mat"))
        .iter()
        .find(|row| row.source == NEXT)
        .unwrap()
        .clone()
}

#[test]
fn reference_focus_reveals_the_target_and_keeps_picking_protected() {
    let root = material_project();
    let id = EntityId::from_raw(23);
    let mut data = xgc_store::load_world(&root.0.join(FIRST)).unwrap();
    data.entities[0].id = id;
    xgc_store::save_world(&root.0.join(NEXT), &data).unwrap();
    let bytes = fs::read(root.0.join(NEXT)).unwrap();
    let mut state = EditorState::open(&root.0).unwrap();
    state.open_scene(NEXT).unwrap();
    state.select(Some(id));
    state.toggle_inspector_pin();
    let view = state.scene_view().unwrap();
    view.toggle_flag(id, Column::Picking);
    view.field_query = "core.name".into();
    state.search_objects("No such object");
    assert_eq!(state.scene_view().unwrap().outline().matches(), Some(0));
    state.open_scene(FIRST).unwrap();
    let row = material_row(&state);
    state.locate_resource(&row).unwrap();
    assert_eq!(state.current_scene(), Some(NEXT));
    assert_eq!(state.selected(), Some(id));
    assert!(state.inspector_pin().is_none());
    let view = state.scene_view().unwrap();
    assert!(view.object_query().is_empty() && view.outline().index(id).is_some());
    assert_eq!(view.field_query, "render.material");
    assert!(!view.flags().pickable(id));
    assert!(!state.is_dirty() && !state.can_undo());
    assert_eq!(fs::read(root.0.join(NEXT)).unwrap(), bytes);
}

#[test]
fn stale_or_misdirected_reference_cannot_save_or_discard_the_draft() {
    let root = material_project();
    fs::copy(root.0.join(FIRST), root.0.join(NEXT)).unwrap();
    let mut state = EditorState::open(&root.0).unwrap();
    let row = material_row(&state);
    state.select(Some(GROUND));
    state.checkpoint();
    state.set_entity_position(GROUND, [8., 1., 0.]).unwrap();
    let bytes = fs::read(root.0.join(FIRST)).unwrap();
    assert!(state.locate_resource(&row).is_err());
    let mut prefab = row.clone();
    prefab.prefab = true;
    let mut stale = row.clone();
    stale.reference = "obsolete".into();
    for (path, issue) in [(FIRST, row.clone()), (NEXT, prefab), (NEXT, stale)] {
        let mut review = Review::new(
            Destination::Scene(path.into(), Some(Box::new(issue))),
            &mut state,
        );
        for choice in [Choice::Save, Choice::Discard] {
            assert!(review.decide(&mut state, choice).is_err());
            assert!(state.is_dirty() && state.can_undo());
            assert_eq!(state.current_scene(), Some(FIRST));
            assert_eq!(fs::read(root.0.join(FIRST)).unwrap(), bytes);
        }
    }
    let mut review = Review::new(
        Destination::Scene(NEXT.into(), Some(Box::new(row))),
        &mut state,
    );
    review.decide(&mut state, Choice::Save).unwrap();
    assert_eq!(state.current_scene(), Some(NEXT));
    assert_eq!(state.selected(), Some(GROUND));
    assert_eq!(state.scene_view().unwrap().field_query, "render.material");
}

#[test]
fn play_and_reopening_the_project_cannot_reuse_other_worlds() {
    let (root, mut state) = matching_scenes();
    state.select(Some(ID));
    state.scene_view().unwrap().orbit.toggle_projection();
    state.play(Default::default()).unwrap();
    state.search_objects("Pillar");
    assert!(state.scene_view().is_none() && state.open_scene(NEXT).is_err());
    state.stop();
    let view = state.scene_view().unwrap();
    assert!(view.object_query().is_empty());
    assert_eq!(view.orbit.projection(), "Orthographic");
    state.open_scene(NEXT).unwrap();
    state.select(Some(OTHER));
    super::open(&root.0).execute(&mut state, None).unwrap();
    assert_eq!(state.current_scene(), Some(FIRST));
    assert!(state.selected().is_none());
    state.open_scene(NEXT).unwrap();
    assert!(state.selected().is_none());
    state.open_scene(FIRST).unwrap();
    assert_eq!(
        state.scene_view().unwrap().orbit.projection(),
        "Perspective"
    );
}

#[test]
fn dawnline_roundtrip_preserves_camera_and_search_at_three_aspects() {
    let root = Scratch::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/Dawnline");
    let ridge = "scenes/Ridge.json";
    let summit = "scenes/Summit.json";
    fs::create_dir_all(root.0.join("scenes")).unwrap();
    let files = ["project.xgc", "input.ron", "locales.ron", ridge, summit];
    for name in files {
        fs::copy(source.join(name), root.0.join(name)).unwrap();
    }
    let mut state = EditorState::load(&root.0, false).unwrap();
    let world = state.world().world_data();
    let id = EntityId::from_raw(3);
    assert!(state.world().key(id).is_some());
    state.select(Some(id));
    state.search_objects("Hood");
    let view = state.scene_view().unwrap();
    assert!(view.outline().matches().unwrap() > 0);
    view.field_query = "core.transform".into();
    view.orbit.toggle_projection();
    let sizes = [[1280, 720], [1440, 900], [1920, 1080]];
    let poses = sizes.map(|s| view.orbit.view(s));
    state.open_scene(summit).unwrap();
    state.open_scene(ridge).unwrap();
    assert_eq!(state.world().world_data(), world);
    assert_eq!(state.selected(), Some(id));
    let view = state.scene_view().unwrap();
    assert_eq!(sizes.map(|s| view.orbit.view(s)), poses);
    assert_eq!(view.object_query(), "Hood");
    assert_eq!(view.field_query, "core.transform");
    assert!(view.outline().matches().unwrap() > 0);
    for name in files {
        assert_eq!(
            fs::read(source.join(name)).unwrap(),
            fs::read(root.0.join(name)).unwrap()
        );
    }
}

#[test]
fn folding_updates_visible_rows_in_the_current_borrow() {
    let (_root, mut state) = matching_scenes();
    let child = EntityId::from_raw(14);
    let view = state.scene_view().unwrap();
    assert!(view.outline().index(child).is_some());
    view.fold(ID);
    assert!(view.outline().index(child).is_none());
    view.fold(ID);
    assert!(view.outline().index(child).is_some());
}

#[test]
fn replacing_a_world_with_the_same_epoch_cannot_keep_old_hits_or_masks() {
    let (_root, mut state) = matching_scenes();
    let leaf = EntityId::from_raw(24);
    state.search_objects("#24");
    let view = state.scene_view().unwrap();
    view.toggle_flag(leaf, Column::Visibility);
    assert_eq!(view.outline().matches(), Some(1));
    let mut data = state.world().world_data();
    data.entities.iter_mut().find(|e| e.id == leaf).unwrap().id = EntityId::from_raw(9);
    data.entities.sort_by_key(|row| row.id.raw());
    let mut replacement = xgc_world::World::new();
    replacement.restore_world_data(&data).unwrap();
    assert_eq!(
        state.world().hierarchy_epoch(),
        replacement.hierarchy_epoch()
    );
    *state.world_mut().unwrap() = replacement;
    let view = state.scene_view().unwrap();
    assert!(view.flags().hidden().is_empty());
    assert_eq!(view.outline().matches(), Some(0));
}
