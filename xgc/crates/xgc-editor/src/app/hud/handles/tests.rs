use super::*;
use xgc_world::Parent;

fn setup() -> (EditorState, EntityId, EntityId, EntityId) {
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
    assert_eq!(hit(&tree, state.world(), pos2(30., 65.)), None);
    assert_eq!(hit(&tree, state.world(), pos2(65., 65.)), Some(id));
    assert_eq!(hit(&tree, state.world(), pos2(65., 40.)), Some(root));
}

struct Surface {
    ctx: egui::Context,
    canvas: Canvas,
    state: EditorState,
}

impl Surface {
    fn frame(&mut self, events: Vec<egui::Event>, focused: bool) {
        let area = rect([0., 0., 1280., 720.]);
        let mut tree = UiLayoutTree::default();
        tree.resolve(self.canvas.world(&self.state), [1280., 720.]);
        let input = egui::RawInput {
            screen_rect: Some(area),
            events,
            focused,
            modifiers: egui::Modifiers::SHIFT,
            ..Default::default()
        };
        let _ = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none())
                .show(ctx, |ui| {
                    let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
                    let id = self.state.selected().unwrap();
                    self.canvas
                        .interact(&response, &mut self.state, &tree, id, area)
                        .unwrap();
                });
        });
    }
    fn split(&mut self) {
        use egui::Event::PointerMoved;
        let origin = pos2(40., 30.);
        self.frame(vec![], true);
        self.frame(vec![PointerMoved(origin), button(origin, true)], true);
        self.frame(vec![PointerMoved(pos2(640., 360.))], true);
        assert!(self.canvas.dragging());
    }
}
fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::SHIFT,
    }
}

#[test]
fn split_keeps_current_rect_and_resizes_with_the_parent() {
    let (state, _, id, _) = setup();
    let before = state.world().world_data();
    let mut canvas = Canvas::new(&state).unwrap();
    canvas.anchors = true;
    let mut app = Surface {
        ctx: egui::Context::default(),
        canvas,
        state,
    };
    app.split();
    assert_eq!(app.state.world().world_data(), before);
    app.frame(vec![button(pos2(640., 360.), false)], true);
    let mut tree = UiLayoutTree::default();
    let e = element(app.state.world(), id).unwrap();
    assert_eq!((e.anchor_min, e.anchor_max), ([0., 0.], [0.5, 0.5]));
    tree.resolve(app.state.world(), [1280., 720.]);
    assert_eq!(tree.get(id).unwrap().rect, [20., 55., 200., 40.]);
    tree.resolve(app.state.world(), [1480., 920.]);
    assert_eq!(tree.get(id).unwrap().rect, [20., 55., 300., 140.]);
    assert!(app.state.undo().unwrap());
    assert_eq!(app.state.world().world_data(), before);
    assert!(!app.state.can_undo());
}

#[test]
fn interrupted_drag_does_not_write_to_a_new_selection_or_revision() {
    for case in 0..3 {
        let (state, root, id, _) = setup();
        let mut canvas = Canvas::new(&state).unwrap();
        canvas.anchors = true;
        let mut app = Surface {
            ctx: egui::Context::default(),
            canvas,
            state,
        };
        app.split();
        if case == 1 {
            app.state.select(Some(root));
        }
        if case == 2 {
            app.state
                .edit_field(
                    id,
                    UiElement::ID.0,
                    "text",
                    xgc_reflect::Value::String("A".into()),
                )
                .unwrap();
        }
        let before = app.state.world().world_data();
        app.frame(vec![button(pos2(640., 360.), false)], case != 0);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.canvas.dragging());
    }
}

#[test]
fn edge_grips_leave_the_text_area_clear_at_preview_scale() {
    let target = rect([245., 215., 175., 17.]);
    for (point, _) in grips(target, target, &UiElement::default(), false) {
        let handle = Rect::from_center_size(point, Vec2::splat(5.));
        assert!(
            !target.intersect(handle).is_positive(),
            "手柄遮挡标题 {point:?}"
        );
    }
}
