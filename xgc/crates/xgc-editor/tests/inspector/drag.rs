//! 从真实命中点驱动数值手势；仅加载当前检出的原生场景，不写工程。
use xgc_base::EntityId;
use xgc_editor::{properties::inspector::Inspector, EditorState};
use xgc_reflect::Component;
use xgc_ui::{
    input::{DesktopClipboard, Key, MouseButton::Left, NamedKey, Stroke},
    layout::Theme,
    NumberBox, WidgetId as Id, WidgetTree as Tree,
};
use xgc_world::{GlobalTransform, Transform};

struct Gesture {
    state: EditorState,
    t: Tree,
    ui: Inspector,
    x: Id,
    origin: [f32; 2],
    scale: f32,
}
impl Gesture {
    fn new(scale: f32) -> Self {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../projects/XGame/scenes/showcase.json");
        let mut state = EditorState::open_snapshot(path).unwrap();
        state.select(Some(EntityId::from_raw(13)));
        let mut t = Tree::new();
        let root = t.root();
        let ui = Inspector::component(&mut t, root, &state, Transform::ID.0).unwrap();
        t.layout([900, 1080], scale.into(), Theme::default(), &mut |s, p| {
            [s.len() as f64 * p * 0.55, 18.]
        })
        .unwrap();
        let x = ui.editor("position", 0).unwrap();
        let r = t.geometry(x).unwrap().visible;
        let origin = std::array::from_fn(|i| ((r.min[i] + r.max[i]) / 2) as f32);
        assert_eq!(t.hit_test(origin.map(|x| x as u32)).unwrap().widget, x);
        Self {
            state,
            t,
            ui,
            x,
            origin,
            scale,
        }
    }
    fn start(&mut self) {
        assert!(self.t.press(Left, self.origin));
    }
    fn sync(&mut self) -> bool {
        self.ui.sync(&mut self.t, Some(&mut self.state)).unwrap()
    }
    fn point(&self, offset: f32) -> [f32; 2] {
        [self.origin[0] + offset * self.scale, self.origin[1]]
    }
    fn slide(&mut self, offset: f32) {
        assert!(self.t.pointer_moved(self.point(offset)));
        assert!(!self.sync());
    }
    fn end(&mut self, offset: f32) -> bool {
        assert!(self.t.release(Left, self.point(offset), 1., None));
        assert!(self.t.finish_input_batch(None));
        self.sync()
    }
    fn cancel(&mut self) {
        assert!(self.t.key(
            Stroke {
                key: Key::Named(NamedKey::Escape),
                text: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default()
            },
            &mut DesktopClipboard::default()
        ));
        self.t.finish_input_batch(None);
        assert!(!self.sync());
    }
    fn value(&self) -> f64 {
        self.t.get::<NumberBox>(self.x).unwrap().value
    }
}

#[test]
fn position_drag_previews_each_sample_then_commits_the_subtree_in_one_step() {
    for scale in [1., 1.25, 1.5] {
        let mut g = Gesture::new(scale);
        let before = g.state.world().world_data();
        assert_eq!(g.value(), -5.);
        g.start();
        for (offset, value) in [(10., -4.9), (40., -4.6), (100., -4.)] {
            g.slide(offset);
            assert_eq!(g.value(), value, "Position X must follow the pointer");
            let scene = g.ui.view_world(&g.state);
            for raw in [13, 14, 15] {
                let key = scene.key(EntityId::from_raw(raw)).unwrap();
                assert_eq!(
                    scene.get::<GlobalTransform>(key).unwrap().position[0],
                    value as f32
                );
            }
            assert_eq!(g.state.world().world_data(), before);
            assert!(!g.state.can_undo());
        }
        assert!(g.end(125.));
        assert_eq!(g.value(), -3.75);
        for raw in [13, 14, 15] {
            let w = g.state.world();
            let key = w.key(EntityId::from_raw(raw)).unwrap();
            assert_eq!(w.get::<GlobalTransform>(key).unwrap().position[0], -3.75);
        }
        let edited = g.state.world().world_data();
        assert!(g.state.undo().unwrap());
        assert_eq!(g.state.world().world_data(), before);
        assert!(!g.state.can_undo());
        assert!(g.state.redo().unwrap());
        assert_eq!(g.state.world().world_data(), edited);
    }
}

#[test]
fn escape_discards_live_drag_and_retains_the_original_number() {
    let mut g = Gesture::new(1.);
    let before = g.state.world().world_data();
    g.start();
    g.slide(50.);
    assert_eq!(g.value(), -4.5);
    g.cancel();
    assert_eq!(g.value(), -5.);
    assert!(!g.state.can_undo() && !g.state.is_dirty());
    assert_eq!(g.state.world().world_data(), before);
}

#[test]
fn first_motion_on_release_uses_its_location_and_dragging_back_keeps_redo() {
    let mut g = Gesture::new(1.);
    let before = g.state.world().world_data();
    g.start();
    assert!(g.end(60.));
    assert_eq!(g.value(), -4.4);
    assert!(g.state.undo().unwrap());
    let root = g.t.root();
    g.ui.remove(&mut g.t).unwrap();
    g.ui = Inspector::component(&mut g.t, root, &g.state, Transform::ID.0).unwrap();
    g.x = g.ui.editor("position", 0).unwrap();
    g.t.layout([900, 1080], 1., Theme::default(), &mut |s, p| {
        [s.len() as f64 * p * 0.55, 18.]
    })
    .unwrap();
    for cancel in [false, true] {
        g.start();
        g.slide(-35.);
        assert_eq!(g.value(), -5.35);
        if cancel {
            g.cancel()
        } else {
            assert!(!g.end(0.));
        }
        assert_eq!(g.value(), -5.);
        assert!(!g.state.can_undo() && g.state.can_redo() && !g.state.is_dirty());
        assert_eq!(g.state.world().world_data(), before);
    }
}

#[test]
fn selection_change_stops_preview_and_rejects_a_late_release() {
    let mut g = Gesture::new(1.);
    let before = g.state.world().world_data();
    g.start();
    g.slide(60.);
    g.state.select(Some(EntityId::from_raw(14)));
    assert!(std::ptr::eq(g.ui.view_world(&g.state), g.state.world()));
    assert!(g.t.release(Left, g.point(70.), 1., None));
    assert!(g.t.finish_input_batch(None));
    assert!(g.ui.sync(&mut g.t, Some(&mut g.state)).is_err());
    assert_eq!(g.value(), -5.);
    assert_eq!(g.state.world().world_data(), before);
    assert!(!g.state.can_undo());
}

#[test]
fn release_followed_by_cancel_in_same_batch_never_submits() {
    let mut g = Gesture::new(1.25);
    g.start();
    g.slide(80.);
    assert!(g.t.release(Left, g.point(85.), 1., None));
    g.cancel();
    assert_eq!(g.value(), -5.);
    assert!(std::ptr::eq(g.ui.view_world(&g.state), g.state.world()));
    assert!(!g.state.can_undo() && !g.state.is_dirty());
}

#[test]
fn pointer_drag_inside_text_draft_never_starts_a_numeric_gesture() {
    let mut g = Gesture::new(1.);
    g.start();
    assert!(!g.end(0.));
    assert!(g.t.draft().is_some());
    g.start();
    g.slide(30.);
    assert_eq!(g.t.dragging(), None);
    assert!(!g.end(30.));
    assert!(g.t.draft().is_some() && !g.state.can_undo());
    assert_eq!(g.value(), -5.);
    assert!(std::ptr::eq(g.ui.view_world(&g.state), g.state.world()));
}
