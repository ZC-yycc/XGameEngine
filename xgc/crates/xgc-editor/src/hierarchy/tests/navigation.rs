//! 用真实编辑状态验证搜索期间的选择和离开后旧操作的边界。
use super::{fixture, id, ParentTrail};

#[test]
fn filtering_a_leaf_cannot_leave_a_hidden_delete_target() {
    let (mut state, _) = fixture();
    let before = state.world().world_data();
    state.select(Some(id(4)));
    state.search_objects("leaf");
    assert!(
        state.request_removal().is_err(),
        "筛选后仍能直接删除不可见的 4"
    );
    assert_eq!(state.world().world_data(), before);
    assert!(state.selection().is_empty() && !state.is_dirty() && !state.can_undo());
    state.search_objects("");
    assert_eq!(state.selected(), Some(id(4)));
}

#[test]
fn filtering_an_ordered_group_invalidates_pending_deletion() {
    let (mut state, _) = fixture();
    let group = vec![id(4), id(2)];
    state.select_many(group.clone());
    let before = state.world().world_data();
    let pending = state.request_removal().unwrap().unwrap();
    state.search_objects("leaf");
    assert!(
        state.apply_removal(&pending).is_err(),
        "原删除确认仍可修改被隐藏的选区"
    );
    assert!(state.selection().is_empty());
    state.search_objects("");
    assert_eq!(state.selection(), group);
    assert!(state.apply_removal(&pending).is_err());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn parent_trail_must_not_return_into_an_identical_edit_world() {
    let (mut first, _) = fixture();
    let (mut other, _) = fixture();
    let mut trail = ParentTrail::default();
    first.select(Some(id(2)));
    assert!(trail.up(&mut first, &mut "rotation".into()));
    other.select(Some(id(1)));
    assert!(
        trail.back(&mut other).is_none(),
        "相同编号的另一个世界接收了旧返回"
    );
    assert_eq!(other.selected(), Some(id(1)));
}

#[test]
fn parent_trail_cannot_cross_two_play_sessions_at_the_same_generation() {
    let (mut state, _) = fixture();
    let mut trail = ParentTrail::default();
    state.play(Default::default()).unwrap();
    state.select(Some(id(2)));
    assert!(trail.up(&mut state, &mut "rotation".into()));
    let generation = state.play_scene_generation();
    state.stop();
    state.play(Default::default()).unwrap();
    assert_eq!(state.play_scene_generation(), generation);
    state.select(Some(id(1)));
    assert!(
        trail.back(&mut state).is_none(),
        "同一代次的另一轮试玩接收了旧返回"
    );
    assert_eq!(state.selected(), Some(id(1)));
}

#[test]
fn name_change_cannot_leave_a_stale_search_delete_target() {
    let (mut state, _) = fixture();
    state.select(Some(id(4)));
    state.search_objects("Other");
    let world = state.world_mut().unwrap();
    let key = world.key(id(4)).unwrap();
    world.get_mut::<xgc_world::Name>(key).unwrap().value = "Changed".into();
    let before = state.world().world_data();
    assert!(
        state.request_removal().is_err(),
        "改名后沿用旧命中删除了已筛掉的实体"
    );
    assert_eq!(state.world().world_data(), before);
    assert!(state.selected().is_none());
}

#[test]
fn a_filtered_out_row_cannot_be_chosen_by_a_stale_target() {
    let (mut state, mut outline) = fixture();
    state.select(Some(id(2)));
    outline.search(&state, "leaf");
    for (toggle, range) in [(false, false), (true, false), (false, true)] {
        outline.choose(&mut state, id(4), toggle, range);
        assert_eq!(state.selection(), [id(2)]);
    }
}

use crate::{
    scene_ops::views::navigation::{RowAction, RowClick, RowPart},
    scene_view::flags::Column,
    EditorState,
};
use xgc_world::{Name, Parent, World};

fn click(time: f64) -> RowClick {
    RowClick {
        point: [11., 22.],
        time,
        delay: 0.4,
        distance: 5.,
        toggle: false,
        range: false,
    }
}

fn tap(state: &mut EditorState, slot: usize, part: RowPart, click: RowClick) -> Option<RowAction> {
    state
        .press_hierarchy_row(slot, part)?
        .release(state, slot, part, click)
}

fn long_list() -> EditorState {
    let mut world = World::new();
    for n in 0..200 {
        world.spawn((Name {
            value: format!("row {n}"),
        },));
    }
    for (parent, label) in [(0, "First child"), (199, "Last child")] {
        world.spawn((
            Name {
                value: label.into(),
            },
            Parent { entity: id(parent) },
        ));
    }
    EditorState::new(world)
}

#[test]
fn releasing_on_a_reused_world_slot_does_not_select_the_replacement() {
    let mut state = long_list();
    state.select(Some(id(17)));
    let view = state.scene_view().unwrap();
    view.set_hierarchy_window(usize::MAX, 6);
    let old = view.row(5).unwrap().id;
    let press = state.press_hierarchy_row(5, RowPart::Body).unwrap();
    let world = state.world_mut().unwrap();
    let key = world.key(old).unwrap();
    assert!(world.despawn(key));
    let new_key = world.spawn((
        Name {
            value: "Replacement".into(),
        },
        Parent { entity: id(199) },
    ));
    assert_eq!(new_key.index(), key.index());
    let new = world.entity(new_key).unwrap();
    assert_ne!(new, old);
    assert_eq!(state.scene_view().unwrap().row(5).unwrap().id, new);
    assert_eq!(press.release(&mut state, 5, RowPart::Body, click(1.)), None);
    assert_eq!(state.selected(), Some(id(17)));
    assert_eq!(
        tap(&mut state, 5, RowPart::Body, click(1.1)),
        Some(RowAction::Selected)
    );
    assert_eq!(state.selected(), Some(new));
}

#[test]
fn quick_changes_of_row_never_frame_the_second_object() {
    use xgc_render::{MeshCache, Renderer};
    let tmp = crate::fixtures::static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let mut renderer = Renderer::new(MeshCache::with_assets(state.asset_paths()));
    let size = [640, 360];
    let before = state.scene_view().unwrap().orbit.view(size);
    assert_eq!(
        tap(&mut state, 0, RowPart::Body, click(1.)),
        Some(RowAction::Selected)
    );
    assert_eq!(state.selected(), Some(id(13)));
    assert_eq!(
        tap(&mut state, 3, RowPart::Body, click(1.1)),
        Some(RowAction::Selected)
    );
    assert_eq!(state.selected(), Some(id(22)));
    let draw = |state: &mut EditorState, renderer: &mut Renderer| {
        state
            .with_scene_view(|state, view| {
                view.apply_scene_focus(state, renderer, size).unwrap();
                view.orbit.view(size)
            })
            .unwrap()
    };
    assert_eq!(draw(&mut state, &mut renderer), before);
    assert_eq!(
        tap(&mut state, 3, RowPart::Body, click(1.2)),
        Some(RowAction::Focus)
    );
    assert_ne!(draw(&mut state, &mut renderer), before);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn first_click_preserves_the_row_for_double_click_and_controls_are_separate() {
    let mut state = long_list();
    let before = state.world().world_data();
    state.scene_view().unwrap().set_hierarchy_window(11, 12);
    for (t, action) in [(1., RowAction::Selected), (1.2, RowAction::Focus)] {
        assert_eq!(tap(&mut state, 7, RowPart::Body, click(t)), Some(action));
        assert_eq!(state.selected(), Some(id(17)));
        let view = state.scene_view().unwrap();
        assert_eq!(view.first_row(), 11);
        assert_eq!(view.row(7).unwrap().id, id(17));
    }
    state.scene_view().unwrap().set_hierarchy_window(0, 12);
    let press = state.press_hierarchy_row(0, RowPart::Body).unwrap();
    assert_eq!(press.release(&mut state, 0, RowPart::Fold, click(2.)), None);
    assert!(!state.scene_view().unwrap().row(0).unwrap().collapsed);
    assert_eq!(
        tap(&mut state, 0, RowPart::Fold, click(2.1)),
        Some(RowAction::Fold)
    );
    assert!(state.scene_view().unwrap().row(0).unwrap().collapsed);
    assert_eq!(state.scene_view().unwrap().row(1).unwrap().id, id(1));
    assert_eq!(
        tap(&mut state, 0, RowPart::Flag(Column::Picking), click(2.2)),
        Some(RowAction::Flag)
    );
    assert_eq!(state.selected(), Some(id(17)));
    assert!(!state.scene_view().unwrap().flags().pickable(id(200)));
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn a_delayed_release_cannot_cancel_the_next_press_or_cross_a_world() {
    let (mut state, _) = fixture();
    let (mut other, _) = fixture();
    let press = |state: &mut EditorState| state.press_hierarchy_row(2, RowPart::Body).unwrap();
    let old = press(&mut state);
    let fresh = press(&mut state);
    assert_eq!(old.release(&mut state, 2, RowPart::Body, click(1.)), None);
    assert_eq!(
        fresh.release(&mut state, 2, RowPart::Body, click(1.1)),
        Some(RowAction::Selected)
    );
    assert_eq!(
        press(&mut state).release(&mut other, 2, RowPart::Body, click(1.2)),
        None
    );
    assert!(other.selected().is_none());
    let previous = press(&mut state);
    state.search_objects("#2");
    assert_eq!(state.scene_view().unwrap().row(2).unwrap().id, id(2));
    assert_eq!(
        previous.release(&mut state, 2, RowPart::Body, click(1.3)),
        None
    );
    let prior = press(&mut state);
    state.scene_view().unwrap().interrupt_row_clicks();
    assert_eq!(
        prior.release(&mut state, 2, RowPart::Body, click(1.4)),
        None
    );
    let from_edit = press(&mut state);
    state.play(Default::default()).unwrap();
    assert!(state.press_hierarchy_row(2, RowPart::Body).is_none());
    state.stop();
    assert_eq!(
        from_edit.release(&mut state, 2, RowPart::Body, click(1.5)),
        None
    );
    assert!(!state.is_dirty());
}

#[test]
fn escape_restores_the_same_top_row_fold_and_selection_after_preview() {
    let mut state = long_list();
    let before = state.world().world_data();
    state.select(Some(id(0)));
    let view = state.scene_view().unwrap();
    view.fold(id(0));
    view.set_hierarchy_window(usize::MAX, 8);
    let top = view.row(0).unwrap();
    assert_eq!(view.row(7).unwrap().id, id(201));
    state.search_objects("FIRST child");
    assert_eq!(state.preview_object(true), Some(id(200)));
    assert_eq!(state.scene_view().unwrap().row(1).unwrap().id, id(200));
    state.search_objects("");
    assert_eq!(state.selected(), Some(id(0)));
    let view = state.scene_view().unwrap();
    assert_eq!(view.row(0), Some(top));
    assert!(view.outline().collapsed(id(0)));
    assert!(view.outline().index(id(200)).is_none());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn finding_an_offscreen_child_and_accepting_it_reveals_collapsed_ancestors() {
    let mut state = long_list();
    let before = state.world().world_data();
    let view = state.scene_view().unwrap();
    view.set_hierarchy_window(0, 8);
    view.fold(id(199));
    assert!(view.outline().index(id(201)).is_none());
    state.search_objects("LAST child");
    let view = state.scene_view().unwrap();
    assert!(view.row(0).unwrap().context);
    assert_eq!(view.row(1).unwrap().id, id(201));
    assert!(view.row(2).is_none());
    assert_eq!(
        tap(&mut state, 1, RowPart::Body, click(1.)),
        Some(RowAction::Selected)
    );
    assert_eq!(state.inspected(), Some(id(201)));
    assert_eq!(state.accept_object_search(), Some(id(201)));
    let view = state.scene_view().unwrap();
    assert!(view.object_query().is_empty() && !view.outline().collapsed(id(199)));
    assert_eq!(view.row(7).unwrap().id, id(201));
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn arrows_skip_ancestors_and_external_reveal_supersedes_the_search_origin() {
    let (mut state, _) = fixture();
    state.select(Some(id(4)));
    state.search_objects("Leaf");
    assert!(state.selected().is_none());
    assert_eq!(
        tap(&mut state, 1, RowPart::Body, click(1.)),
        Some(RowAction::Selected)
    );
    assert!(state.accept_object_search().is_none());
    assert_eq!(state.preview_object(true), Some(id(2)));
    assert_eq!(state.preview_object(true), Some(id(3)));
    assert_eq!(state.preview_object(false), Some(id(2)));
    state.search_objects("");
    assert_eq!(state.selected(), Some(id(4)));
    state.scene_view().unwrap().fold(id(1));
    state.search_objects("#");
    assert!(state.accept_object_search().is_none());
    assert!(!state.reveal_object(Some(id(100))));
    assert_eq!(state.scene_view().unwrap().object_query(), "#");
    assert!(state.reveal_object(Some(id(2))));
    state.search_objects("");
    assert_eq!(state.selected(), Some(id(2)));
    let view = state.scene_view().unwrap();
    assert!(view.outline().index(id(2)).is_some() && !view.outline().collapsed(id(1)));
    state.search_objects("#2x");
    assert_eq!(state.preview_object(true), None);
    assert_eq!(state.accept_object_search(), None);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn component_filter_toggles_against_registration_and_refreshes_after_undo() {
    let (mut state, _) = fixture();
    state.select(Some(id(4)));
    let view = state.scene_view().unwrap();
    view.show_ids(false);
    assert!(view.row_id_label(2).is_none());
    assert_eq!(view.row(2).unwrap().copy_id(), "2");
    assert_eq!(state.selected(), Some(id(4)));
    state.toggle_object_component("core.parent").unwrap();
    assert_eq!(state.scene_view().unwrap().outline().matches(), Some(3));
    state.toggle_object_component("core.parent").unwrap();
    assert!(state.scene_view().unwrap().object_query().is_empty());
    assert_eq!(state.selected(), Some(id(4)));
    state.search_objects("leaf");
    state.toggle_object_component("core.parent").unwrap();
    assert_eq!(state.scene_view().unwrap().outline().matches(), Some(2));
    assert!(state.toggle_object_component("core.par").is_err());
    assert_eq!(
        state.scene_view().unwrap().object_query(),
        "leaf t:core.parent"
    );
    state.search_objects("t:render.mesh");
    assert_eq!(state.scene_view().unwrap().outline().matches(), Some(0));
    state.add_component(id(4), "render.mesh").unwrap();
    assert_eq!(state.scene_view().unwrap().outline().matches(), Some(1));
    assert_eq!(state.preview_object(true), Some(id(4)));
    assert!(state.undo().unwrap());
    assert_eq!(state.scene_view().unwrap().outline().matches(), Some(0));
    assert!(state.selected().is_none());
    assert!(!state.is_dirty() && state.can_redo());
}

#[test]
fn parent_back_and_escape_restore_the_live_chain_and_separate_queries() {
    let (mut state, _) = fixture();
    state.select(Some(id(4)));
    state.search_objects("Leaf #2");
    assert_eq!(state.preview_object(true), Some(id(2)));
    state.scene_view().unwrap().field_query = "core.parent".into();
    assert!(state.visit_parent());
    assert_eq!(state.selected(), Some(id(1)));
    state.scene_view().unwrap().field_query = "core.name".into();
    assert!(state.visit_parent());
    assert_eq!(state.selected(), Some(id(0)));
    for (n, query) in [(1, "core.name"), (2, "core.parent")] {
        assert!(state.return_to_child());
        assert_eq!(state.selected(), Some(id(n)));
        let view = state.scene_view().unwrap();
        assert_eq!(view.field_query, query);
        assert_eq!(view.object_query(), "Leaf #2");
    }
    assert!(!state.return_to_child());
    state.search_objects("");
    assert_eq!(state.selected(), Some(id(4)));
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn full_integer_id_remains_exact_without_changing_the_author_name() {
    let mut world = World::new();
    world.reserve_entity_ids(9_007_199_254_740_993);
    let label = "长名称 Long name ".repeat(40);
    world.spawn((Name { value: label },));
    let mut state = EditorState::new(world);
    let before = state.world().world_data();
    let query = "#9007199254740993";
    state.search_objects(query);
    let view = state.scene_view().unwrap();
    assert_eq!(view.row_id_label(0).as_deref(), Some(query));
    view.show_ids(false);
    assert!(view.row_id_label(0).is_none());
    assert_eq!(view.row(0).unwrap().copy_id(), "9007199254740993");
    assert_eq!(
        state.accept_object_search(),
        Some(id(9_007_199_254_740_993))
    );
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn entering_play_between_clicks_or_parent_visits_breaks_the_sequence() {
    let (mut state, _) = fixture();
    assert_eq!(
        tap(&mut state, 2, RowPart::Body, click(1.)),
        Some(RowAction::Selected)
    );
    state.play(Default::default()).unwrap();
    state.stop();
    assert_eq!(
        tap(&mut state, 2, RowPart::Body, click(1.1)),
        Some(RowAction::Selected)
    );
    assert!(state.visit_parent());
    state.play(Default::default()).unwrap();
    state.stop();
    assert!(!state.return_to_child());
    assert_eq!(state.selected(), Some(id(1)));
}

#[test]
fn scrolling_away_and_back_cancels_the_press_even_if_the_same_row_returns() {
    let mut state = long_list();
    state.scene_view().unwrap().set_hierarchy_window(0, 5);
    let pressed = state.press_hierarchy_row(0, RowPart::Body).unwrap();
    let view = state.scene_view().unwrap();
    view.set_hierarchy_window(1, 5);
    view.set_hierarchy_window(0, 5);
    assert_eq!(
        pressed.release(&mut state, 0, RowPart::Body, click(0.)),
        None
    );
    assert!(state.selected().is_none());
    let view = state.scene_view().unwrap();
    view.set_hierarchy_window(0, 0);
    assert!(view.row(0).is_none());
    assert!(state.press_hierarchy_row(0, RowPart::Body).is_none());
}

#[test]
fn selection_and_field_inspection_agree_for_hidden_ids_and_folded_ranges() {
    let (mut state, _) = fixture();
    assert_eq!(
        tap(&mut state, 1, RowPart::Fold, click(1.)),
        Some(RowAction::Fold)
    );
    assert!(state.selected().is_none());
    assert_eq!(
        tap(&mut state, 2, RowPart::Body, click(1.1)),
        Some(RowAction::Selected)
    );
    assert_eq!(state.inspected(), Some(id(3)));
    let mut shift = click(1.2);
    shift.range = true;
    assert_eq!(
        tap(&mut state, 0, RowPart::Body, shift),
        Some(RowAction::Selected)
    );
    assert_eq!(state.selection(), [3, 0, 1].map(id));
    let mut ctrl = click(1.3);
    ctrl.toggle = true;
    assert_eq!(
        tap(&mut state, 0, RowPart::Body, ctrl),
        Some(RowAction::Selected)
    );
    assert_eq!(state.selection(), [3, 1].map(id));
    state.scene_view().unwrap().show_ids(false);
    assert_eq!(
        tap(&mut state, 1, RowPart::Body, click(1.4)),
        Some(RowAction::Selected)
    );
    assert_eq!(state.inspected(), Some(id(1)));
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn scene_ray_and_background_take_precedence_over_a_search_preview() {
    use crate::scene_view::{flags::SceneFlags, picking::SceneRay, Orbit};
    use xgc_render::{MeshCache, Renderer};
    let mut state = EditorState::demo();
    let world = state.world().world_data();
    let camera = state.entities()[0].id;
    let target = state.entities()[1].id;
    let mut renderer = Renderer::new(MeshCache::with_assets(state.asset_paths()));
    let orbit = Orbit::from_world(state.world());
    for (point, expected) in [([400., 212.5], Some(target)), ([201., 101.], None)] {
        state.select(Some(camera));
        state.search_objects("camera");
        let ray = SceneRay::new(&orbit, [800, 450], [200., 100.], [400., 225.], point).unwrap();
        assert_eq!(
            ray.select(&mut state, &mut renderer, &SceneFlags::default())
                .unwrap(),
            expected
        );
        assert!(
            state.scene_view().unwrap().object_query().is_empty(),
            "外部选择仍受旧检索控制"
        );
        state.search_objects("");
        assert_eq!(state.selected(), expected);
    }
    assert_eq!(state.world().world_data(), world);
    assert!(!state.is_dirty() && !state.can_undo());
}
