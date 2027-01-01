//! 直接驱动项目与快照。检查未提交的世界、共享文件、领号和历史，而非依赖面板布局。
mod placement;
mod review;
use super::{
    apply::Group,
    instances::Instances,
    placement::{position, Action as PlaceAction, Mode},
    EditorState, EntityId,
};
use crate::fixtures::prefabs::{add_leaf, project, ASSET, MANIFEST, META, OTHER, SCENE};
use std::{fs, path::Path};
use xgc_host::prefab::PrefabChange;
use xgc_world::{Component, Name, Value};

const ROOT: EntityId = EntityId::from_raw(22);
const MIDDLE: EntityId = EntityId::from_raw(23);
const TOP: EntityId = EntityId::from_raw(24);
fn rename(state: &mut EditorState, name: &str) {
    state
        .edit_field(MIDDLE, Name::ID.0, "value", Value::String(name.into()))
        .unwrap();
}

fn snapshot(root: &Path) -> [(Vec<u8>, std::time::SystemTime); 5] {
    [ASSET, META, SCENE, OTHER, MANIFEST].map(|name| {
        let p = root.join(name);
        (
            fs::read(&p).unwrap(),
            fs::metadata(&p).unwrap().modified().unwrap(),
        )
    })
}

#[test]
fn review_projects_only_authored_fields_and_respects_selection_over_pin() {
    let (dir, mut state) = project();
    state.set_entity_position(ROOT, [2., 5., 7.]).unwrap();
    let empty = state.preview_prefab().unwrap();
    assert!(empty.view(&state).unwrap().plan().changes().is_empty());
    assert!(empty.commit(&mut state).is_err());
    state.toggle_inspector_pin();
    state.select(Some(MIDDLE));
    rename(&mut state, "中段");
    let before = snapshot(&dir.0);
    let world = state.world().world_data();
    let undo = state.undo.len();
    let action = state.preview_prefab().unwrap();
    let review = action.view(&state).unwrap();
    assert_eq!(state.inspected(), Some(ROOT));
    assert_eq!(review.selected(), MIDDLE);
    assert_eq!(review.root, ROOT);
    assert_eq!(review.placement.as_ref().unwrap().position, [2., 5., 7.]);
    assert_eq!(review.parent, None);
    assert_eq!(review.changes(Group::Changed).count(), 1);
    assert!(
        matches!(review.plan().changes(), [PrefabChange::Field {component,path,before: Value::String(old),after: Value::String(new),..}]
        if component=="core.name" && path=="value" && old=="Middle" && new=="中段")
    );
    assert_eq!(review.plan().scene_writes().count(), 0);
    action.close(&mut state).unwrap();
    assert!(before == snapshot(&dir.0));
    assert_eq!(state.world().world_data(), world);
    assert_eq!(state.undo.len(), undo);
    assert_eq!(
        state.preview_prefab().unwrap().commit(&mut state).unwrap(),
        3
    );
    let after = snapshot(&dir.0);
    assert!(before[1..] == after[1..]);
    assert!(fs::read_to_string(dir.0.join(ASSET))
        .unwrap()
        .contains("中段"));
    assert!(state.is_dirty());
}

#[test]
fn stale_review_never_uses_a_reopened_or_reselected_target() {
    let (dir, mut state) = project();
    rename(&mut state, "Pending");
    let first = state.preview_prefab().unwrap();
    let mut reopened = EditorState::open(&dir.0).unwrap();
    reopened.select(Some(ROOT));
    rename(&mut reopened, "Pending");
    assert_eq!(state.world().world_data(), reopened.world().world_data());
    let files = snapshot(&dir.0);
    assert!(first.view(&reopened).is_err());
    assert!(first.commit(&mut reopened).is_err());
    let selected = state.preview_prefab().unwrap();
    state.select(Some(MIDDLE));
    state.select(Some(ROOT));
    assert!(selected.commit(&mut state).is_err());
    let history = state.preview_prefab().unwrap();
    assert!(state.undo().unwrap());
    assert!(state.redo().unwrap());
    assert!(history.commit(&mut state).is_err());
    let play = state.preview_prefab().unwrap();
    state.play(Default::default()).unwrap();
    assert!(state.preview_prefab().is_err());
    state.stop();
    assert!(play.commit(&mut state).is_err());
    assert!(snapshot(&dir.0) == files);
}

#[test]
fn conflicts_never_substitute_a_new_plan_or_recover_in_preview() {
    let (dir, mut state) = project();
    rename(&mut state, "Pending");
    let pending = dir.0.join(".xgc-prefab-apply.pending");
    fs::write(&pending, b"pending").unwrap();
    assert!(state.preview_prefab().is_err());
    assert_eq!(fs::read(&pending).unwrap(), b"pending");
    fs::remove_file(pending).unwrap();
    let action = state.preview_prefab().unwrap();
    let draft = state.world().world_data();
    let mut other = EditorState::open(dir.0.join(OTHER)).unwrap();
    let id = other
        .instantiate_prefab_file(Path::new(ASSET), None)
        .unwrap();
    other.save().unwrap();
    let files = snapshot(&dir.0);
    assert!(action.commit(&mut state).is_err());
    assert!(snapshot(&dir.0) == files);
    let retry = state.preview_prefab().unwrap();
    assert!(retry
        .view(&state)
        .unwrap()
        .plan()
        .shared_instances()
        .iter()
        .any(|r| r.scene == OTHER && r.id == id && r.saved && !r.draft));
    let mut changed = files[0].0.clone();
    changed.push(b' ');
    fs::write(dir.0.join(ASSET), &changed).unwrap();
    assert!(retry.commit(&mut state).is_err());
    assert_eq!(fs::read(dir.0.join(ASSET)).unwrap(), changed);
    assert_eq!(state.world().world_data(), draft);
    assert!(state.is_dirty() && state.can_undo());
}

#[test]
fn new_member_reserves_once_and_undo_only_removes_its_draft_link() {
    let (dir, mut state) = project();
    let leaf = add_leaf(&mut state);
    let next = || {
        xgc_store::load_project(&dir.0.join(MANIFEST))
            .unwrap()
            .next_entity_id
    };
    let id = next();
    let files = snapshot(&dir.0);
    let action = state.preview_prefab().unwrap();
    let review = action.view(&state).unwrap();
    assert!(review.plan().writes_manifest());
    assert_eq!(review.plan().added_source(), Some(EntityId::from_raw(id)));
    assert!(review
        .changes(Group::Added)
        .any(|change| matches!(change,PrefabChange::Member{name,added:true,..} if name=="灯座")));
    action.close(&mut state).unwrap();
    assert!(snapshot(&dir.0) == files);
    state.preview_prefab().unwrap().commit(&mut state).unwrap();
    assert_eq!(state.prefab_instance(leaf).unwrap().source_id, id);
    let saved = snapshot(&dir.0);
    assert_eq!(next(), id + 1);
    assert!(state.undo().unwrap());
    assert!(state.world().key(leaf).is_some() && state.prefab_instance(leaf).is_none());
    assert!(saved == snapshot(&dir.0));
    assert!(saved[1..4] == files[1..4]);
}

#[test]
fn removal_detaches_saved_members_across_scenes_and_cleans_history() {
    let (dir, mut state) = project();
    let mut other = EditorState::open(dir.0.join(OTHER)).unwrap();
    let second = other
        .instantiate_prefab_file(Path::new(ASSET), None)
        .unwrap();
    other.save().unwrap();
    state.select(Some(TOP));
    state.delete_selected().unwrap();
    state.select(Some(ROOT));
    let files = snapshot(&dir.0);
    let action = state.preview_prefab().unwrap();
    let review = action.view(&state).unwrap();
    assert!(!review.plan().writes_manifest());
    assert!(review
        .changes(Group::Removed)
        .any(|change| matches!(change,PrefabChange::Member{name,added:false,..} if name=="Top")));
    assert_eq!(review.plan().scene_writes().count(), 2);
    for (scene, id) in [(SCENE, TOP), (OTHER, EntityId::from_raw(second.raw() + 2))] {
        assert!(review
            .plan()
            .scene_writes()
            .any(|(path, ids)| path == scene && ids == [id]));
    }
    assert!(snapshot(&dir.0) == files);
    action.commit(&mut state).unwrap();
    for (scene, id) in [(SCENE, TOP), (OTHER, EntityId::from_raw(second.raw() + 2))] {
        let saved = EditorState::open(dir.0.join(scene)).unwrap();
        assert!(saved.world().key(id).is_some() && saved.prefab_instance(id).is_none());
    }
    assert!(state.undo().unwrap());
    assert!(state.world().key(TOP).is_some() && state.prefab_instance(TOP).is_none());
    assert!(state.redo().unwrap());
    assert!(state.world().key(TOP).is_none());
    assert_eq!(files[4], snapshot(&dir.0)[4]);
}
#[test]
fn preview_tracks_indirect_variant_instances_and_rejects_a_changed_layer() {
    let (project, mut state) = project();
    let root = &project.0;
    let mut base = "3444c856a89c3140a1b95ceed99f4989".to_owned();
    for (i, name) in ["Bronze", "Brass"].iter().enumerate() {
        let path = root.join(format!("Prefabs/{name}.prefab.json"));
        xgc_store::save_prefab(
            &path,
            &xgc_store::PrefabDefinition::Variant {
                base: format!("guid://{base}"),
                overrides: vec![],
                structure: vec![],
            },
        )
        .unwrap();
        base = format!("{:032x}", i + 99);
        fs::write(
            path.with_extension("json.meta"),
            format!("(guid: \"{base}\", kind: Prefab)"),
        )
        .unwrap();
    }
    let mut other = EditorState::open(root.join(OTHER)).unwrap();
    let id = other
        .instantiate_prefab_file(Path::new("Prefabs/Brass.prefab.json"), None)
        .unwrap();
    other.save().unwrap();
    rename(&mut state, "中段");
    let action = state.preview_prefab().unwrap();
    let review = action.view(&state).unwrap();
    let plan = review.plan();
    let row = plan
        .shared_instances()
        .iter()
        .find(|r| r.scene == OTHER && r.id == id)
        .unwrap();
    assert!(row.saved && !row.draft);
    assert_eq!(row.variant.as_deref(), Some("Prefabs/Brass.prefab.json"));
    assert_eq!(plan.dependent_assets().count(), 2);
    let asset = fs::read(root.join(ASSET)).unwrap();
    let path = root.join("Prefabs/Bronze.prefab.json");
    let mut bytes = fs::read(&path).unwrap();
    bytes.push(b' ');
    fs::write(&path, &bytes).unwrap();
    assert!(action
        .commit(&mut state)
        .unwrap_err()
        .contains("files changed"));
    assert!(fs::read(root.join(ASSET)).unwrap() == asset && fs::read(path).unwrap() == bytes);
    assert!(state.is_dirty());
}

#[test]
fn overrides_follow_one_root_and_invalidate_after_reopening() {
    let (dir, mut state) = project();
    let second = state
        .instantiate_prefab_file(Path::new(ASSET), None)
        .unwrap();
    state.set_entity_position(ROOT, [2., 5., 7.]).unwrap();
    let mut cache = Instances::default();
    cache.refresh(&state, true);
    let desc = cache.describe(&state, ROOT, state.prefab_instance(ROOT).unwrap());
    assert!(!desc.children && desc.fields.is_empty() && desc.error.is_none());
    rename(&mut state, "Revised");
    cache.refresh(&state, false);
    let desc = cache.describe(&state, MIDDLE, state.prefab_instance(MIDDLE).unwrap());
    assert_eq!((desc.path, desc.root), (Some(ASSET), Some(ROOT)));
    assert_eq!(desc.fields, ["core.name.value"]);
    assert!(
        cache
            .describe(&state, ROOT, state.prefab_instance(ROOT).unwrap())
            .children
    );
    assert!(
        !cache
            .describe(&state, second, state.prefab_instance(second).unwrap())
            .children
    );
    state.select(Some(ROOT));
    state.preview_prefab().unwrap().commit(&mut state).unwrap();
    cache = Instances::default();
    cache.refresh(&state, false);
    assert!(
        !cache
            .describe(&state, ROOT, state.prefab_instance(ROOT).unwrap())
            .children
    );
    assert!(
        cache
            .describe(&state, second, state.prefab_instance(second).unwrap())
            .children
    );
    let reopened = EditorState::open(&dir.0).unwrap();
    fs::write(dir.0.join(ASSET), b"invalid").unwrap();
    assert!(cache.resolve_source(&reopened, MIDDLE).is_err());
    let desc = cache.describe(&reopened, MIDDLE, reopened.prefab_instance(MIDDLE).unwrap());
    assert!(desc.path.is_none() && desc.error.is_some());
}

fn precise(state: &mut EditorState) -> PlaceAction {
    state.edit_placement_path(ASSET.into());
    state.preview_placement(Mode::Exact, None).unwrap()
}

#[test]
fn placement_rejects_reopened_scenes_and_changed_sources_before_allocating() {
    let (dir, mut state) = project();
    let item = precise(&mut state);
    let mut reopened = EditorState::open(&dir.0).unwrap();
    let files = snapshot(&dir.0);
    assert!(item.commit(&mut reopened).is_err());
    assert!(snapshot(&dir.0) == files && !reopened.can_undo());
    let item = precise(&mut reopened);
    let before = reopened.world().world_data();
    let path = dir.0.join(ASSET);
    let changed = fs::read_to_string(&path)
        .unwrap()
        .replace("Middle", "Revised");
    fs::write(&path, changed).unwrap();
    let files = snapshot(&dir.0);
    item.edit_coordinates(&mut reopened, ["NaN", "0", "0"].map(str::to_owned))
        .unwrap();
    assert!(item.commit(&mut reopened).is_err());
    item.edit_coordinates(&mut reopened, ["1", "2", "3"].map(str::to_owned))
        .unwrap();
    assert!(item.commit(&mut reopened).is_err());
    assert!(snapshot(&dir.0) == files);
    assert_eq!(reopened.world().world_data(), before);
    assert!(!reopened.can_undo());
}

#[test]
fn precise_coordinates_and_surface_snap_preserve_one_placement_transaction() {
    let (dir, mut state) = project();
    let before = snapshot(&dir.0);
    let count = state.world().len();
    let item = precise(&mut state);
    for invalid in ["", "NaN", "inf", "-Infinity", "1e90"] {
        assert!(position(&[invalid, "0", "1"].map(str::to_owned)).is_none());
    }
    let input = [" -1.7 ", "2.3", "3.75"].map(str::to_owned);
    let xyz = position(&input).unwrap();
    item.edit_coordinates(&mut state, input).unwrap();
    let (point, root) = item.view(&state).unwrap().surface(xyz, Some(1.));
    assert_eq!(point, [-2., 2.3, 4.]);
    assert_eq!(point, root);
    assert!(snapshot(&dir.0) == before);
    let placed = item.commit(&mut state).unwrap();
    assert_eq!(state.entity_position(placed), Some(xyz));
    assert_eq!(state.world().len(), count + 3);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().len(), count);
    assert!(state.redo().unwrap());
    state.save().unwrap();
    let reopened = EditorState::open(&dir.0).unwrap();
    assert_eq!(reopened.entity_position(placed), Some(xyz));
    assert_eq!(reopened.world().len(), count + 3);
    assert_eq!(fs::read(dir.0.join(ASSET)).unwrap(), before[0].0);
}

#[test]
fn links_prefab_rechecks_a_cached_guid_after_a_move_and_disappearance() {
    let (dir, state) = project();
    let mut cache = Instances::default();
    assert_eq!(cache.resolve_source(&state, TOP).unwrap(), ASSET);
    let moved = "Prefabs/Renamed.prefab.json";
    let root = &dir.0;
    fs::rename(root.join(ASSET), root.join(moved)).unwrap();
    fs::rename(root.join(META), root.join(format!("{moved}.meta"))).unwrap();
    fs::copy(root.join(moved), root.join(ASSET)).unwrap();
    assert_eq!(cache.resolve_source(&state, TOP).unwrap(), moved);
    fs::remove_file(root.join(moved)).unwrap();
    assert!(cache.resolve_source(&state, TOP).is_err());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn links_prefab_locate_preserves_the_browser_and_prepared_placement() {
    use crate::{assets_ops::browser::Browser, properties::Draft, AssetKind};
    let (dir, mut state) = project();
    let other = "Prefabs/other/Pillar.prefab.json";
    fs::create_dir(dir.0.join("Prefabs/other")).unwrap();
    fs::copy(dir.0.join(ASSET), dir.0.join(other)).unwrap();
    let ready = precise(&mut state);
    let mut instances = Instances::default();
    let mut browser = Browser::open(&state).unwrap();
    let world = state.world().world_data();
    let disk = snapshot(&dir.0);
    let filter = std::collections::BTreeSet::from([AssetKind::Prefab]);
    browser.filter("other", filter.clone());
    browser
        .select(&browser.hit(browser.position(other).unwrap()).unwrap())
        .unwrap();
    let locate = |browser: &mut Browser, instances: &mut Instances| {
        browser.reveal_prefab(&state, instances, Draft::new(&state, TOP))
    };
    locate(&mut browser, &mut instances).unwrap();
    assert_eq!(browser.selected().unwrap().path, ASSET);
    assert_eq!(browser.count(), 1);
    browser.leave_source();
    assert_eq!(browser.selected().unwrap().path, other);
    assert_eq!(browser.query(), "other");
    assert_eq!(browser.kinds(), &filter);
    locate(&mut browser, &mut instances).unwrap();
    let extra = dir.0.join(format!("{other}.meta"));
    fs::copy(dir.0.join(META), &extra).unwrap();
    assert!(locate(&mut browser, &mut instances).is_err());
    assert_eq!(browser.selected().unwrap().path, other);
    assert!(instances
        .describe(&state, TOP, state.prefab_instance(TOP).unwrap())
        .error
        .is_some());
    fs::remove_file(extra).unwrap();
    locate(&mut browser, &mut instances).unwrap();
    assert_eq!(browser.selected().unwrap().path, ASSET);
    assert_eq!(state.selected(), Some(ROOT));
    let delayed = Draft::new(&state, TOP);
    state.select(Some(MIDDLE));
    assert!(browser
        .reveal_prefab(&state, &mut instances, delayed)
        .is_err());
    assert_eq!(
        browser.selected().unwrap().path,
        ASSET,
        "Stale menu dismissed the current result"
    );
    browser.leave_source();
    assert_eq!(browser.selected().unwrap().path, other);
    assert_eq!(state.world().world_data(), world);
    assert!(!state.is_dirty() && !state.can_undo());
    assert!(snapshot(&dir.0) == disk);
    let point = [8., 3., 7.];
    ready
        .edit_coordinates(&mut state, point.map(|v| v.to_string()))
        .unwrap();
    let id = ready.commit(&mut state).unwrap();
    assert_eq!(state.entity_position(id), Some(point));
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn links_prefab_revert_after_a_guid_move_affects_only_the_selected_instance() {
    let (dir, mut state) = project();
    let second = state
        .instantiate_prefab_file(Path::new(ASSET), Some([7., 8., 9.]))
        .unwrap();
    let source = state.prefab_instance(MIDDLE).unwrap().clone();
    assert!(source.source.starts_with("guid://"));
    let peer = state
        .world()
        .entity_keys()
        .find_map(|(id, _)| {
            let link = state.prefab_instance(id)?;
            (link.source_id == source.source_id
                && state.world().prefab_root(id).ok() == Some(second))
            .then_some(id)
        })
        .unwrap();
    assert_eq!(state.prefab_instance(peer).unwrap().source, source.source);
    rename(&mut state, "First");
    state
        .edit_field(peer, Name::ID.0, "value", Value::String("Second".into()))
        .unwrap();
    state.save().unwrap();
    let mut state = EditorState::open(&dir.0).unwrap();
    let moved = "Prefabs/Renamed.prefab.json";
    fs::rename(dir.0.join(ASSET), dir.0.join(moved)).unwrap();
    fs::rename(dir.0.join(META), dir.0.join(format!("{moved}.meta"))).unwrap();
    // 故意让旧路径仍有一份未改名的同名预制体。只有按身份读新路径才能得到修改后的名字。
    fs::copy(dir.0.join(moved), dir.0.join(ASSET)).unwrap();
    let asset = dir.0.join(moved);
    let mut world = xgc_store::load_prefab(&asset).unwrap().into_flat().unwrap();
    let member = world
        .entities
        .iter_mut()
        .find(|e| e.id.raw() == source.source_id)
        .unwrap();
    let field = member
        .components
        .iter_mut()
        .find(|c| c.component == Name::ID)
        .unwrap()
        .fields
        .iter_mut()
        .find(|(key, _)| key == "value")
        .unwrap();
    field.1 = Value::String("Revised member".into());
    xgc_store::save_prefab(&asset, &xgc_store::PrefabDefinition::Flat { world }).unwrap();
    let name = |state: &EditorState, id: EntityId| {
        state
            .world()
            .get::<Name>(state.world().key(id).unwrap())
            .unwrap()
            .value
            .clone()
    };
    let before = state.world().world_data();
    state.select(Some(peer));
    state.revert_selected_prefab().unwrap();
    assert_eq!(name(&state, MIDDLE), "First");
    let restored = name(&state, peer);
    assert_eq!(restored, "Revised member");
    assert_eq!(state.entity_position(second), Some([7., 8., 9.]));
    assert!(state.is_dirty());
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
    assert!(state.redo().unwrap());
    assert_eq!(name(&state, peer), restored);
    assert_eq!(name(&state, MIDDLE), "First");
}
