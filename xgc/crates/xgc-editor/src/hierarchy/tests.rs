//! 在真实编辑世界上检验搜索、选择和父子操作，不依赖树控件、字体或窗口。
use super::{
    outline::Outline,
    parenting::{parent, Moving, ParentTrail},
};
use crate::EditorState;
use xgc_base::EntityId;
use xgc_world::{GlobalTransform, Name, Parent, PrefabInstance, Transform, World};

mod navigation;

fn id(n: u64) -> EntityId {
    EntityId::from_raw(n)
}

fn fixture() -> (EditorState, Outline) {
    let mut world = World::new();
    for (label, owner) in [
        ("Root", None),
        ("Middle", Some(0)),
        ("Leaf", Some(1)),
        ("Leaf", Some(0)),
        ("Other", None),
    ] {
        let name = Name {
            value: label.into(),
        };
        if let Some(n) = owner {
            world.spawn((name, Parent { entity: id(n) }));
        } else {
            world.spawn((name,));
        }
    }
    let state = EditorState::new(world);
    let mut tree = Outline::default();
    tree.rebuild(state.world());
    tree.unfiltered(state.world(), None);
    (state, tree)
}

#[test]
fn search_keeps_ancestors_but_keyboard_only_visits_matches() {
    let (mut state, mut tree) = fixture();
    let before = state.world().world_data();
    tree.search(&state, "lEaF");
    assert_eq!(tree.matches(), Some(2));
    assert_eq!(tree.visible, [0, 1, 2, 3]);
    assert!(tree.context_row(1) && !tree.context_row(2));
    assert_eq!(tree.enter_target(Some(id(1))), None);
    assert_eq!(tree.next_hit(None, true), Some(id(2)));
    assert_eq!(tree.next_hit(Some(id(2)), true), Some(id(3)));
    assert_eq!(tree.next_hit(Some(id(3)), false), Some(id(2)));
    assert_eq!(tree.enter_target(Some(id(3))), Some(id(3)));
    tree.search(&state, "#2 t:core.name");
    assert_eq!(tree.enter_target(None), Some(id(2)));
    tree.search(&state, "#2x");
    assert_eq!(tree.matches(), Some(0));
    assert_eq!(tree.next_hit(None, false), None);
    state.select(Some(id(2)));
    tree.clear_filtered_selection(&mut state);
    assert!(state.selection().is_empty());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn name_column_change_invalidates_search_without_a_world_revision() {
    let (mut state, mut tree) = fixture();
    tree.search(&state, "leaf");
    let world = state.world_mut().unwrap();
    let revision = world.revision();
    let key = world.key(id(2)).unwrap();
    world.get_mut::<Name>(key).unwrap().value = "Twig".into();
    assert_eq!(revision, world.revision());
    tree.search(&state, "leaf");
    assert_eq!(tree.matches(), Some(1));
    assert_eq!(tree.visible, [0, 3]);
    assert_eq!(tree.enter_target(None), Some(id(3)));
}

#[test]
fn range_and_toggle_keep_the_anchor_and_skip_folded_rows() {
    let (mut state, mut tree) = fixture();
    tree.fold(id(1));
    tree.unfiltered(state.world(), None);
    tree.choose(&mut state, id(3), false, false);
    tree.choose(&mut state, id(0), false, true);
    assert_eq!(state.selection(), [3, 0, 1].map(id));
    tree.choose(&mut state, id(1), false, true);
    assert_eq!(state.selection(), [3, 1].map(id));
    tree.choose(&mut state, id(4), true, true);
    assert_eq!(state.selection(), [3, 1, 4].map(id));
    tree.choose(&mut state, id(3), true, false);
    assert_eq!(state.selection(), [1, 4].map(id));
    tree.unfiltered(state.world(), Some(id(2)));
    assert!(!tree.collapsed(id(1)));
    assert_eq!(tree.index(id(2)), Some(2));
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn cancelling_a_filter_restores_an_ordered_group_but_never_a_partial_group() {
    let (mut state, mut tree) = fixture();
    let original = [3, 2].map(id);
    state.select_many(original.to_vec());
    for remove in [false, true] {
        tree.search(&state, "other");
        assert!(tree.visible_group(&mut state).is_empty());
        assert!(state.selection().is_empty());
        state.select(Some(id(4)));
        if remove {
            let world = state.world_mut().unwrap();
            let key = world.key(id(2)).unwrap();
            assert!(world.despawn(key));
        }
        tree.clear_search(&mut state);
        if remove {
            assert!(state.selection().is_empty());
        } else {
            assert_eq!(state.selection(), original);
        }
    }
}

#[test]
fn play_keeps_a_single_preview_and_restores_the_edit_group() {
    let (mut state, mut tree) = fixture();
    let before = [3, 2].map(id);
    state.select_many(before.to_vec());
    state.play(Default::default()).unwrap();
    state.select(Some(id(2)));
    tree.search(&state, "other");
    tree.choose(&mut state, id(4), true, true);
    assert_eq!(state.selected(), Some(id(4)));
    tree.clear_search(&mut state);
    assert_eq!(state.selected(), Some(id(2)));
    state.stop();
    assert_eq!(state.selection(), before);
}

#[test]
fn parent_navigation_restores_each_query_and_refuses_a_removed_child() {
    let (mut state, _) = fixture();
    let mut trail = ParentTrail::default();
    state.select(Some(id(2)));
    let mut fields = "rotation".to_owned();
    assert!(trail.up(&mut state, &mut fields));
    assert!(fields.is_empty());
    fields.push_str("position");
    assert!(trail.up(&mut state, &mut fields));
    assert_eq!(state.selected(), Some(id(0)));
    assert_eq!(trail.back(&mut state).as_deref(), Some("position"));
    assert_eq!(state.selected(), Some(id(1)));
    assert_eq!(trail.back(&mut state).as_deref(), Some("rotation"));
    assert_eq!(state.selected(), Some(id(2)));
    assert!(trail.up(&mut state, &mut fields));
    let world = state.world_mut().unwrap();
    let key = world.key(id(2)).unwrap();
    assert!(world.despawn(key));
    assert!(trail.back(&mut state).is_none());
    assert_eq!(state.selected(), Some(id(1)));
}

#[test]
fn old_drag_cannot_commit_on_reselection_or_an_identical_world() {
    let (mut state, _) = fixture();
    let original = [1, 3].map(id);
    state.select_many(original.to_vec());
    let before = state.world().world_data();
    let drag = Moving::begin(&state, id(1));
    let (mut other, _) = fixture();
    other.select_many(original.to_vec());
    assert!(drag.clone().commit(&mut other, None, [720, 480]).is_err());
    state.select(None);
    state.select_many(original.to_vec());
    assert!(drag.commit(&mut state, None, [720, 480]).is_err());
    for target in [state, other] {
        assert_eq!(target.world().world_data(), before);
        assert_eq!(target.selection(), original);
        assert!(!target.can_undo() && !target.is_dirty());
    }
}

#[test]
fn drag_moves_only_roots_and_rejects_cycles_without_partial_changes() {
    let mut state = EditorState::default();
    let root = state.spawn_entity("Root").unwrap();
    let child = state.spawn_entity("Child").unwrap();
    let other = state.spawn_entity("Other").unwrap();
    assert!(state.reparent(&[child], Some(root), [720, 480]).unwrap());
    let before = state.world().world_data();
    state.select_many(vec![root, child]);
    let drag = Moving::begin(&state, child);
    assert!(drag.commit(&mut state, Some(child), [720, 480]).is_err());
    assert_eq!(state.world().world_data(), before);
    let drag = Moving::begin(&state, child);
    assert_eq!(
        drag.commit(&mut state, Some(other), [720, 480]).unwrap(),
        Some(root)
    );
    assert_eq!(parent(state.world(), root), Some(other));
    assert_eq!(parent(state.world(), child), Some(root));
    assert_eq!(state.selection(), [root, child]);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}

pub(crate) fn pose(w: &World, n: u64) -> GlobalTransform {
    let k = w.key(id(n)).unwrap();
    let local = w.get::<Transform>(k).unwrap();
    match w.get::<Parent>(k).map(|p| p.entity) {
        None => GlobalTransform::from_local(local),
        Some(p) => GlobalTransform::compose(&pose(w, p.raw()), local),
    }
}
pub(crate) fn same(a: GlobalTransform, b: GlobalTransform) {
    for (x, y) in a
        .position
        .into_iter()
        .chain(a.rotation)
        .chain(a.scale)
        .zip(b.position.into_iter().chain(b.rotation).chain(b.scale))
    {
        assert!((x - y).abs() < 0.0001, "{a:?} / {b:?}");
    }
}

fn showcase() -> EditorState {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../projects/XGame/scenes/showcase.json");
    let mut world = World::new();
    world
        .restore_world_data(&xgc_store::load_world(&path).unwrap())
        .unwrap();
    EditorState::new(world)
}

#[test]
fn reparent_preserves_nested_prefab_links_and_world_poses_in_one_edit() {
    let mut state = showcase();
    let before = state.world().world_data();
    let ids = [22, 23, 24].map(id);
    let snapshot = |state: &EditorState| {
        ids.map(|id| {
            let w = state.world();
            let key = w.key(id).unwrap();
            let link = w.get::<PrefabInstance>(key).unwrap().clone();
            (link, pose(w, id.raw()))
        })
    };
    let expected = snapshot(&state);
    state.select_many(ids.to_vec());
    assert_eq!(
        Moving::begin(&state, id(23))
            .commit(&mut state, Some(id(14)), [1280, 720])
            .unwrap(),
        Some(id(22))
    );
    assert_eq!(parent(state.world(), id(22)), Some(id(14)));
    assert_eq!(parent(state.world(), id(23)), Some(id(22)));
    for ((link, pose), (original, global)) in snapshot(&state).into_iter().zip(expected) {
        assert_eq!(link, original);
        same(pose, global);
    }
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(before, state.world().world_data());
}

#[test]
fn hud_reparent_preserves_resolved_rect_and_undo_restores_offsets() {
    use xgc_world::{UiElement, UiLayoutTree};
    let mut world = World::new();
    let owner = world.spawn((UiElement {
        offset_min: [20., 40.],
        offset_max: [280., 160.],
        ..Default::default()
    },));
    let root = world.entity(owner).unwrap();
    let key = world.spawn((UiElement {
        anchor_min: [0.3, 0.1],
        anchor_max: [0.7, 0.5],
        ..Default::default()
    },));
    let child = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    let original = state.world().world_data();
    let size = [720, 1280];
    let rect = |world: &World| {
        let mut layout = UiLayoutTree::default();
        layout.resolve(world, size.map(|n| n as f32));
        layout.get(child).unwrap().rect
    };
    let initial = rect(state.world());
    state.select(Some(root));
    assert!(state.reparent(&[child], Some(root), size).unwrap());
    assert_eq!(state.selected(), Some(root));
    assert_eq!(parent(state.world(), child), Some(root));
    assert!(rect(state.world())
        .into_iter()
        .zip(initial)
        .all(|(a, b)| (a - b).abs() < 0.001));
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.world().world_data(), original);
}

#[test]
fn hierarchy_reparent_protects_prefab_member_from_external_children() {
    let state = showcase();
    let w = state.world();
    let key = w.key(id(23)).unwrap();
    assert!(!w.get::<PrefabInstance>(key).unwrap().root);
    assert!(w.key(id(14)).is_some());
    // 来源删去子项时，恢复预制体会移除该成员，不能给它挂普通子项。
    assert!(w
        .plan_reparent(&[id(14)], Some(id(23)), [720, 1280])
        .is_err());
}

#[test]
fn hierarchy_reparent_protects_prefab_boundaries_even_inside_an_ordinary_branch() {
    let mut w = World::new();
    let outer = w.spawn((
        Transform::default(),
        GlobalTransform::default(),
        PrefabInstance {
            root: true,
            source: "A".into(),
            ..Default::default()
        },
    ));
    let group = w.spawn((Transform::default(), GlobalTransform::default()));
    let container = w.entity(group).unwrap();
    w.spawn((
        Transform::default(),
        GlobalTransform::default(),
        Parent { entity: container },
        PrefabInstance {
            root: true,
            source: "B".into(),
            ..Default::default()
        },
    ));
    assert!(w
        .plan_reparent(&[container], w.entity(outer), [1280, 720])
        .is_err());
}

#[test]
fn hierarchy_reparent_uses_local_fields_for_stale_poses_and_detaches_orphans() {
    let mut w = World::new();
    let key = w.spawn((
        Transform {
            position: [-3., 1., 2.],
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let p = w.entity(key).unwrap();
    let key = w.spawn((
        Transform {
            position: [4., -2., 1.],
            ..Default::default()
        },
        GlobalTransform::default(),
        Parent { entity: id(999) },
    ));
    let orphan = w.entity(key).unwrap();
    let old = w.world_data();
    assert_eq!(w.selection_roots(&[orphan, orphan]).unwrap(), [orphan]);
    assert!(w
        .plan_reparent(&[orphan], None, [1280, 720])
        .unwrap()
        .is_valid());
    let plan = w.plan_reparent(&[orphan], Some(p), [1280, 720]).unwrap();
    assert_eq!(w.world_data(), old);
    let mut state = EditorState::new(w);
    state.apply_edit_plan(&plan).unwrap();
    let w = state.world();
    let k = w.key(orphan).unwrap();
    assert_eq!(w.get::<Transform>(k).unwrap().position, [7., -3., -1.]);
    assert_eq!(w.get::<GlobalTransform>(k).unwrap().position, [4., -2., 1.]);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), old);
}

#[test]
fn object_review_cannot_resume_after_reselection() {
    let (mut state, _) = fixture();
    state.select(Some(id(0)));
    let before = state.world().world_data();
    let review = state.review_removal().unwrap();
    state.select(None);
    state.select(Some(id(0)));
    assert!(state.apply_removal(&review).is_err());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn object_review_cannot_delete_an_identical_scene() {
    let (mut source, _) = fixture();
    source.select(Some(id(0)));
    let review = source.review_removal().unwrap();
    let (mut other, _) = fixture();
    other.select(Some(id(0)));
    let before = other.world().world_data();
    assert!(other.apply_removal(&review).is_err());
    assert_eq!(other.world().world_data(), before);
    assert!(!other.can_undo());
}

#[test]
fn hierarchy_removal_rejects_existing_cycle_without_erasing_neighbors() {
    let mut world = World::new();
    let a = world.spawn((Parent::default(),));
    let id = world.entity(a).unwrap();
    let b = world.spawn((Parent { entity: id },));
    let second = world.entity(b).unwrap();
    world.get_mut::<Parent>(a).unwrap().entity = second;
    world.spawn(());
    let mut state = EditorState::new(world);
    state.select(Some(id));
    let before = state.world().world_data();
    let problem = state.delete_selected().unwrap_err();
    assert!(problem.contains("cycle"), "{problem}");
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
}

#[test]
fn removal_reviews_overlapping_roots_once_and_commits_or_cancels() {
    let (mut state, _) = fixture();
    let before = state.world().world_data();
    state.select_many(vec![id(0), id(1)]);
    let review = state.request_removal().unwrap().unwrap();
    assert_eq!(
        review
            .entries
            .iter()
            .map(|&(entity, _)| entity)
            .collect::<Vec<_>>(),
        [id(0), id(1), id(2), id(3)]
    );
    drop(review);
    assert!(!state.is_dirty() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
    let review = state.request_removal().unwrap().unwrap();
    state.apply_removal(&review).unwrap();
    assert_eq!(state.world().len(), 1);
    assert!(state.world().key(id(4)).is_some());
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
    state.select(Some(id(4)));
    assert!(state.request_removal().unwrap().is_none());
    assert!(state.world().key(id(4)).is_none());
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}
