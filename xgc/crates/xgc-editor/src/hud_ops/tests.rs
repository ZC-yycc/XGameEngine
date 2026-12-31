use super::*;
use xgc_world::Parent;
pub(crate) fn setup() -> (EditorState, EntityId, EntityId, EntityId) {
    let mut w = World::new();
    let key = w.spawn((
        UiElement {
            anchor_max: [1., 1.],
            offset_min: [40., 30.],
            offset_max: [-40., -30.],
            clip_children: true,
            ..Default::default()
        },
        UiLayout::default(),
    ));
    let root = w.entity(key).unwrap();
    let step = w.spawn((Parent { entity: root },));
    let plain = w.entity(step).unwrap();
    let key = w.spawn((
        UiElement {
            offset_min: [-20., 25.],
            offset_max: [180., 65.],
            ..Default::default()
        },
        UiLayout::default(),
        Parent { entity: plain },
    ));
    let id = w.entity(key).unwrap();
    let key = w.spawn((
        UiElement {
            visible: false,
            ..Default::default()
        },
        UiLayout::default(),
        Parent { entity: root },
    ));
    let hidden = w.entity(key).unwrap();
    let mut state = EditorState::new(w);
    state.select(Some(id));
    (state, root, id, hidden)
}

#[test]
fn hit_respects_nested_clips_and_draw_order() {
    let (state, root, id, hidden) = setup();
    let mut tree = UiLayoutTree::default();
    tree.resolve(state.world(), [1280., 720.]);
    assert_eq!(tree.parent_rect(id), Some([40., 30., 1200., 660.]));
    assert_eq!(tree.get(id).unwrap().rect, [20., 55., 200., 40.]);
    assert!(!tree.get(hidden).unwrap().visible);
    assert_eq!(hit(&tree, state.world(), [30., 65.]), None);
    assert_eq!(hit(&tree, state.world(), [65., 65.]), Some(id));
    assert_eq!(hit(&tree, state.world(), [65., 40.]), Some(root));
}

fn start(state: &EditorState, handle: Handle) -> Drag {
    let mut tree = UiLayoutTree::default();
    tree.resolve(state.world(), [1280., 720.]);
    Drag::begin(
        state,
        &tree,
        handle,
        [30., 45.],
        View {
            image: [10., 30., 640., 360.],
            size: [1280, 720],
        },
    )
    .unwrap()
}

#[test]
fn scaled_move_uses_the_release_once_and_restores_the_complete_snapshot() {
    let (mut state, _, id, _) = setup();
    let before = state.world().world_data();
    let mut drag = start(&state, Handle::Move);
    assert!(drag.update([50., 50.]));
    assert_eq!(element(drag.world(), id).unwrap().offset_min, [20., 35.]);
    assert_eq!(state.world().world_data(), before);
    drag.finish(&mut state, [60., 60.]).unwrap();
    let changed = element(state.world(), id).unwrap();
    assert_eq!(changed.offset_min, [40., 55.]);
    assert_eq!(changed.offset_max, [240., 95.]);
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
    for end in [[30., 45.], [f32::NAN, 0.]] {
        start(&state, Handle::Move).finish(&mut state, end).unwrap();
        assert!(state.can_redo() && !state.can_undo());
    }
}

#[test]
fn split_anchor_reflows_and_edges_stop_at_one_pixel() {
    let (mut state, _, id, _) = setup();
    let mut tree = UiLayoutTree::default();
    let layout = |tree: &mut UiLayoutTree, state: &EditorState, size| {
        tree.resolve(state.world(), size);
        tree.get(id).unwrap().rect
    };
    start(&state, Handle::AnchorMax)
        .finish(&mut state, [330., 210.])
        .unwrap();
    assert_eq!(element(state.world(), id).unwrap().anchor_max, [0.5, 0.5]);
    assert_eq!(
        layout(&mut tree, &state, [1280., 720.]),
        [20., 55., 200., 40.]
    );
    assert_eq!(
        layout(&mut tree, &state, [1480., 920.]),
        [20., 55., 300., 140.]
    );
    assert!(state.undo().unwrap());
    start(&state, Handle::Edge([-1, 1]))
        .finish(&mut state, [230., -90.])
        .unwrap();
    assert_eq!(
        layout(&mut tree, &state, [1280., 720.]),
        [219., 55., 1., 1.]
    );
}

#[test]
fn interrupted_edit_never_commits_to_a_different_selection_or_world() {
    let (mut state, root, id, _) = setup();
    let drag = start(&state, Handle::AnchorPair);
    state.select(Some(root));
    state.select(Some(id));
    drag.finish(&mut state, [100., 125.]).unwrap();
    assert!(!state.can_undo());
    let drag = start(&state, Handle::Move);
    let (mut other, _, _, _) = setup();
    drag.finish(&mut other, [200., 225.]).unwrap();
    assert!(!other.can_undo());
}

#[test]
fn input_preview_keeps_keyboard_and_pointer_inside_the_snapshot() {
    use xgc_world::{HostUiInput, UiInteraction, UiPointerEdge::*};
    let mut world = World::new();
    let [left, right] = [10., 190.].map(|x| {
        let k = world.spawn((
            UiElement {
                kind: "button".into(),
                offset_min: [x, 20.],
                offset_max: [x + 90., 60.],
                ..Default::default()
            },
            UiLayout::default(),
            UiInteraction::default(),
        ));
        world.entity(k).unwrap()
    });
    let mut state = EditorState::new(world);
    let before = state.world().world_data();
    let mut probe = Probe::new(&state, [320, 240], false).unwrap();
    for (navigation, confirm, id) in [
        (Some("tab"), false, left),
        (Some("right"), false, right),
        (None, true, right),
    ] {
        assert_eq!(
            probe.apply(HostUiInput {
                navigation,
                confirm,
                ..Default::default()
            }),
            Some(id)
        );
        state.select(Some(id));
        probe.follow_selection(&state);
        assert!(probe.current(&state, [320, 240]));
        assert_eq!(probe.interaction(id).unwrap().clicked, confirm);
    }
    let point = Some([45., 40.]);
    for cancel in [true, false] {
        probe.apply(HostUiInput {
            position: point,
            primary_down: true,
            pointer_edges: vec![Press(point)],
            ..Default::default()
        });
        if cancel {
            probe.cancel_press();
        }
        let next = probe.apply(HostUiInput {
            position: point,
            pointer_edges: vec![Release(point)],
            ..Default::default()
        });
        assert_eq!(next, (!cancel).then_some(left));
    }
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo());
    assert!(!probe.current(&state, [640, 480]));
}

#[test]
fn canvas_preview_keeps_scene_lighting_before_and_during_drag() {
    let (mut state, _, _, _) = setup();
    let mut lighting = state.world().environment().clone();
    lighting.lights.clear();
    state.world_mut().unwrap().set_environment(lighting.clone());
    let before = state.world().world_data();
    let mut drag = start(&state, Handle::Move);
    assert_eq!(drag.world().environment(), &lighting);
    assert!(drag.update([180., 70.]));
    assert_eq!(drag.world().environment(), &lighting);
    assert_eq!(state.world().world_data(), before);
}
