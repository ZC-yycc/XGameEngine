use crate::{fixtures::static_project, scene_view::flags::Column, EditorState};
use xgc_base::EntityId;

fn id(n: u64) -> EntityId {
    EntityId::from_raw(n)
}

#[test]
fn inherited_controls_cannot_silently_create_a_local_lock() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(id(22)));
    let view = state.scene_view().unwrap();
    for col in [Column::Picking, Column::Visibility] {
        view.toggle_flag(id(13), col);
        assert!(view.flags().inherited(col, id(14)));
        view.toggle_flag(id(14), col);
        view.toggle_flag(id(13), col);
        assert!(
            view.flags().pickable(id(14)),
            "恢复父级后子对象仍被意外禁选"
        );
        assert!(view.flags().pickable(id(15)));
    }
    assert_eq!(state.selected(), Some(id(22)));
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn isolation_keeps_the_original_hidden_branches_and_locks() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let before = state.world().world_data();
    let view = state.scene_view().unwrap();
    view.toggle_flag(id(15), Column::Visibility);
    view.toggle_flag(id(14), Column::Picking);
    view.fold(id(13));
    state.select_many(vec![id(14), id(13)]);
    assert!(state.toggle_scene_isolation().unwrap());
    state.search_objects("#22");
    state.select(None);
    let view = state.scene_view().unwrap();
    assert!(view.outline().index(id(13)).is_none());
    assert!(view.flags().pickable(id(13)));
    assert!(!view.flags().pickable(id(14)) && !view.flags().hidden().contains(&id(14)));
    assert!(view.flags().hidden().contains(&id(15)));
    assert!(view.flags().hidden().contains(&id(22)));
    assert!(!view.flags().pickable(id(23)));
    view.toggle_flag(id(23), Column::Visibility);
    assert!(!state.toggle_scene_isolation().unwrap());
    let flags = state.scene_view().unwrap().flags();
    assert_eq!(flags.hidden().len(), 1);
    assert!(flags.hidden().contains(&id(15)));
    assert!(!flags.pickable(id(14)) && flags.pickable(id(23)));
    assert!(state.selection().is_empty());
    assert_eq!(before, state.world().world_data());
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn lock_and_unlock_only_touch_independent_roots() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let before = state.world().world_data();
    state
        .scene_view()
        .unwrap()
        .toggle_flag(id(14), Column::Picking);
    let selection = vec![id(14), id(13), id(22)];
    state.select_many(selection.clone());
    for locked in [true, false] {
        state.set_selection_picking_locked(locked).unwrap();
        assert_eq!(state.selection_picking_locked().unwrap(), locked);
        assert_eq!(state.selection(), selection);
        let flags = state.scene_view().unwrap().flags();
        assert!(flags.hidden().is_empty());
        for n in [13, 22, 23, 24] {
            assert_eq!(flags.pickable(id(n)), !locked);
        }
        assert!(!flags.pickable(id(14)));
        assert!(flags.inherited(Column::Picking, id(15)));
    }
    state.select(Some(id(15)));
    assert!(!state.selection_picking_locked().unwrap());
    state.set_selection_picking_locked(false).unwrap();
    assert!(!state.scene_view().unwrap().flags().pickable(id(15)));
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn isolation_follows_reparent_undo_and_drops_a_removed_root() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(id(13)));
    state.toggle_scene_isolation().unwrap();
    state.scene_view().unwrap().fold(id(13));
    // 预制体子项禁止单独换父级。失败后隔离范围不动，再移动整棵独立分支。
    assert!(state
        .reparent(&[id(23)], Some(id(13)), [1280, 720])
        .is_err());
    assert!(!state.scene_view().unwrap().flags().pickable(id(23)));
    assert!(state
        .reparent(&[id(22)], Some(id(13)), [1280, 720])
        .unwrap());
    let flags = state.scene_view().unwrap().flags();
    assert!(flags.pickable(id(22)));
    assert!(flags.pickable(id(23)) && flags.pickable(id(24)));
    assert!(state.undo().unwrap());
    assert!(!state.scene_view().unwrap().flags().pickable(id(24)));
    state.select(Some(id(13)));
    let removal = state.request_removal().unwrap().unwrap();
    state.apply_removal(&removal).unwrap();
    let flags = state.scene_view().unwrap().flags();
    assert!(!flags.isolating() && flags.hidden().is_empty() && flags.pickable(id(24)));
    assert!(state.undo().unwrap());
    assert!(!state.scene_view().unwrap().flags().isolating());
}

#[test]
fn invalid_hidden_canvas_and_play_selections_do_not_change_masks() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    assert!(state.toggle_scene_isolation().is_err());
    state.select_many(vec![id(13), id(9999)]);
    assert!(state.set_selection_picking_locked(true).is_err());
    assert!(state.toggle_scene_isolation().is_err());
    assert!(state.scene_view().unwrap().flags().pickable(id(13)));
    state.select(Some(id(13)));
    state
        .scene_view()
        .unwrap()
        .toggle_flag(id(13), Column::Visibility);
    assert!(state.toggle_scene_isolation().is_err());
    state.play(Default::default()).unwrap();
    assert!(state.toggle_scene_isolation().is_err());
    assert!(state.set_selection_picking_locked(true).is_err());
    assert!(state.frame_scene_selection().is_err());
    state.stop();
    let flags = state.scene_view().unwrap().flags();
    assert!(!flags.isolating() && flags.hidden().contains(&id(13)));
    assert!(!flags.any(Column::Picking));
    let (mut hud, root, _, _) = crate::hud_ops::tests::setup();
    hud.select(Some(root));
    assert!(hud.toggle_scene_isolation().is_err());
    assert!(hud.set_selection_picking_locked(true).is_err());
    assert!(!hud.scene_view().unwrap().flags().needs_sync());
}

#[test]
fn bookmark_rebuilds_isolation_and_visibility_reset_preserves_picking() {
    let tmp = static_project();
    std::fs::copy(tmp.0.join("showcase.json"), tmp.0.join("empty.json")).unwrap();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(id(13)));
    state.toggle_scene_isolation().unwrap();
    state.set_selection_picking_locked(true).unwrap();
    state.open_scene("empty.json").unwrap();
    assert!(!state.scene_view().unwrap().flags().needs_sync());
    state.open_scene("showcase.json").unwrap();
    let view = state.scene_view().unwrap();
    assert!(view.flags().isolating() && view.flags().hidden().contains(&id(24)));
    view.reset_flags(Column::Picking);
    assert!(view.flags().pickable(id(14)) && !view.flags().pickable(id(24)));
    view.toggle_flag(id(13), Column::Picking);
    view.reset_flags(Column::Visibility);
    assert!(!view.flags().isolating() && view.flags().hidden().is_empty());
    assert!(!view.flags().pickable(id(14)) && view.flags().pickable(id(24)));
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn play_world_switch_isolates_same_ids_and_restores_edit_masks() {
    let mut flags = crate::scene_view::flags::SceneFlags::default();
    let rows = [(id(1), 0, true), (id(2), 1, false), (id(3), 0, false)];
    flags.isolate(vec![id(1)], &rows);
    flags.switch_scene(true);
    flags.rebuild(&rows);
    assert!(flags.isolating() && !flags.pickable(id(3)));
    flags.switch_scene(true);
    flags.rebuild(&rows);
    assert!(!flags.isolating() && flags.pickable(id(3)));
    flags.toggle(id(1), Column::Picking, &rows);
    flags.switch_scene(false);
    flags.rebuild(&rows);
    assert!(flags.isolating() && flags.pickable(id(1)) && !flags.pickable(id(3)));
}

#[test]
fn frame_selection_in_isolation_includes_both_branches_and_leaves_game_camera_alone() {
    use xgc_render::{MeshCache, Renderer};
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let before = state.world().world_data();
    let mut renderer = Renderer::new(MeshCache::with_assets(state.asset_paths()));
    let bounds = renderer
        .selection_bounds(state.world(), &[13, 14, 15, 22, 23, 24].map(id))
        .unwrap()
        .unwrap();
    let size = [1280, 720];
    let start = state.scene_view().unwrap().orbit.view(size);
    state.select_many(vec![id(13), id(14), id(22)]);
    state.toggle_scene_isolation().unwrap();
    state.frame_scene_selection().unwrap();
    state
        .with_scene_view(|state, view| {
            view.apply_scene_focus(state, &mut renderer, [0, 0])
                .unwrap();
            assert_eq!(view.orbit.view(size), start);
            view.apply_scene_focus(state, &mut renderer, size).unwrap();
            assert_eq!(view.orbit.pose.center, bounds.center());
            assert_ne!(view.orbit.view(size), start);
        })
        .unwrap();
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
}
